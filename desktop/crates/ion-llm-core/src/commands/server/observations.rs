//! Numeric observations from an ownership-verified llama.cpp connection.
use crate::state::AppState;
use crate::IonResult;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

const BODY_LIMIT: usize = 1024 * 1024;
const SLOT_LIMIT: usize = 256;

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RequestObservations {
    Available {
        server_id: u64,
        slots: Vec<SlotObservation>,
        /// Whether the engine guesses ahead (`--spec-type`). It may start
        /// without it, for example with an embedding model. None when it
        /// does not say so for every slot alike.
        speculative: Option<bool>,
    },
    Unavailable {
        server_id: u64,
        reason: &'static str,
    },
}

#[derive(Debug, Serialize)]
pub struct SlotObservation {
    id: u64,
    context_size: u64,
    state: &'static str,
    values: BTreeMap<String, serde_json::Number>,
}

fn exact_integer(value: &serde_json::Number) -> bool {
    (value.is_i64() || value.is_u64())
        && value
            .as_f64()
            .is_some_and(|n| n.abs() <= 9_007_199_254_740_991.0)
}

fn unavailable(server_id: u64) -> RequestObservations {
    RequestObservations::Unavailable {
        server_id,
        reason: "Request values are unavailable for this server. It must be a running ion-managed llama.cpp server with the slots endpoint enabled and accessible using ion's engine key.",
    }
}

pub async fn get_request_observations(
    state: AppState,
    server_id: u64,
) -> IonResult<RequestObservations> {
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = state;
        Ok(unavailable(server_id))
    }
    #[cfg(any(windows, target_os = "linux"))]
    {
        let (host, port) = {
            let slot = state.server.lock().await;
            let Some(current) = slot
                .current
                .as_ref()
                .filter(|current| current.id == server_id)
            else {
                return Ok(unavailable(server_id));
            };
            (current.config.host.clone(), current.config.port)
        };
        #[cfg(windows)]
        let reply = super::windows_probe::observe_slots(
            &state.data_root,
            &host,
            port,
            state.server.clone(),
            server_id,
        )
        .await;
        #[cfg(target_os = "linux")]
        let reply = super::linux_probe::observe_slots(
            &state.data_root,
            &host,
            port,
            state.server.clone(),
            server_id,
        )
        .await;
        let Some(reply) = reply.filter(|reply| reply.status == 200) else {
            return Ok(unavailable(server_id));
        };
        // The probe rechecks process ownership after reading. Recheck the
        // generation once more immediately before exposing the observations.
        let slot = state.server.lock().await;
        if !slot.current.as_ref().is_some_and(|current| {
            current.id == server_id
                && !*current.exited.borrow()
                && current.exited.has_changed().is_ok()
        }) {
            return Ok(unavailable(server_id));
        }
        Ok(parse(&reply.body).map_or_else(
            || unavailable(server_id),
            |(slots, speculative)| RequestObservations::Available {
                server_id,
                slots,
                speculative,
            },
        ))
    }
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
fn parse(bytes: &[u8]) -> Option<(Vec<SlotObservation>, Option<bool>)> {
    if bytes.len() > BODY_LIMIT {
        return None;
    }
    let body: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let rows = body.as_array()?;
    if rows.len() > SLOT_LIMIT {
        return None;
    }
    let mut ids = BTreeSet::new();
    let mut result = Vec::new();
    for row in rows {
        let id = row.get("id")?.as_u64()?;
        let context_size = row.get("n_ctx")?.as_u64()?;
        let active = row.get("is_processing")?.as_bool()?;
        if id > 9_007_199_254_740_991 || context_size > 9_007_199_254_740_991 || !ids.insert(id) {
            return None;
        }
        let mut values = BTreeMap::new();
        let observed = if let Some(params) = row.get("params") {
            let params = params.as_object()?;
            for key in [
                "temperature",
                "top_p",
                "top_k",
                "min_p",
                "repeat_penalty",
                "presence_penalty",
                "frequency_penalty",
                "seed",
                "max_tokens",
            ] {
                if let Some(value) = params.get(key) {
                    let value = value.as_number()?;
                    if !value.as_f64()?.is_finite() {
                        return None;
                    }
                    if matches!(key, "top_k" | "seed" | "max_tokens") && !exact_integer(value) {
                        return None;
                    }
                    values.insert(key.to_owned(), value.clone());
                }
            }
            if let Some(alias) = params.get("n_predict") {
                let number = alias.as_number()?;
                if !exact_integer(number) {
                    return None;
                }
                if let Some(maximum) = values.get("max_tokens") {
                    if maximum != number {
                        return None;
                    }
                } else {
                    values.insert("max_tokens".into(), number.clone());
                }
            }
            if active {
                "active"
            } else {
                "previous"
            }
        } else {
            if active {
                return None;
            }
            "unused"
        };
        result.push(SlotObservation {
            id,
            context_size,
            state: observed,
            values,
        });
    }
    let speculative = rows
        .iter()
        .map(|row| row.get("speculative").and_then(serde_json::Value::as_bool))
        .reduce(|all, one| all.filter(|_| all == one))
        .flatten();
    Some((result, speculative))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_debug_text_and_labels_active_previous_and_unused() {
        let (slots, _) = parse(br#"[
          {"id":0,"n_ctx":4096,"is_processing":true,"prompt":"SECRET","generated":"SECRET","params":{"temperature":0.7,"seed":5,"stop":["SECRET"],"grammar":"SECRET"}},
          {"id":1,"n_ctx":4096,"is_processing":false,"params":{"top_p":0.9}},
          {"id":2,"n_ctx":4096,"is_processing":false}
        ]"#).unwrap();
        assert_eq!(
            (slots[0].state, slots[1].state, slots[2].state),
            ("active", "previous", "unused")
        );
        let text = serde_json::to_string(&slots).unwrap();
        assert!(!text.contains("SECRET"));
        assert_eq!(slots[0].values.len(), 2);
    }

    /// `GET /slots` of b12110, started with `--spec-type ngram-mod`. The
    /// second had an embedding model, so it runs without the guesses.
    #[test]
    fn says_whether_the_engine_guesses_ahead_only_when_it_says_so_itself() {
        let speculative = |body: &str| parse(body.as_bytes()).unwrap().1;
        assert_eq!(
            speculative(include_str!("fixtures/slots-b12110.json")),
            Some(true)
        );
        assert_eq!(
            speculative(include_str!("fixtures/slots-b12110-embedding.json")),
            Some(false)
        );
        let slots = |said: [&str; 2]| {
            let row = |id, said| format!(r#"{{"id":{id},"n_ctx":10,"is_processing":false{said}}}"#);
            speculative(&format!("[{},{}]", row(0, said[0]), row(1, said[1])))
        };
        let (on, off) = (r#","speculative":true"#, r#","speculative":false"#);
        assert_eq!(slots([on, on]), Some(true));
        assert_eq!(slots([off, off]), Some(false));
        for unclear in [
            ["", ""],
            [on, ""],
            ["", on],
            [on, off],
            [r#","speculative":"true""#, on],
        ] {
            assert_eq!(slots(unclear), None, "{unclear:?}");
        }
    }

    #[test]
    fn preserves_numeric_request_values_and_checks_predict_alias() {
        let (slots, _) = parse(br#"[{"id":0,"n_ctx":4096,"is_processing":true,"params":{"temperature":-1,"seed":4294967295,"n_predict":-2}}]"#).unwrap();
        assert_eq!(slots[0].values["max_tokens"].as_i64(), Some(-2));
        assert_eq!(slots[0].values["temperature"].as_i64(), Some(-1));
        assert!(parse(br#"[{"id":0,"n_ctx":4096,"is_processing":false,"params":{"max_tokens":1,"n_predict":2}}]"#).is_none());
        assert!(parse(
            br#"[{"id":0,"n_ctx":4096,"is_processing":false,"params":{"seed":9007199254740993}}]"#
        )
        .is_none());
    }

    #[test]
    fn rejects_malformed_or_excessive_responses_without_truncating() {
        for input in [
            r#"{}"#,
            r#"[{"id":0,"n_ctx":10,"is_processing":true}]"#,
            r#"[{"id":0,"n_ctx":10,"is_processing":false,"params":{"seed":1.5}}]"#,
            r#"[{"id":0,"n_ctx":10,"is_processing":false,"params":{"temperature":"secret"}}]"#,
            r#"[{"id":0,"n_ctx":10,"is_processing":false},{"id":0,"n_ctx":10,"is_processing":false}]"#,
        ] {
            assert!(parse(input.as_bytes()).is_none(), "{input}");
        }
        assert!(parse(&vec![b' '; BODY_LIMIT + 1]).is_none());
        let rows = (0..=SLOT_LIMIT)
            .map(|id| serde_json::json!({"id":id,"n_ctx":4096,"is_processing":false}))
            .collect::<Vec<_>>();
        assert!(parse(&serde_json::to_vec(&rows).unwrap()).is_none());
    }
}
