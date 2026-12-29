//! Best-effort context metadata; never load tensor data or infer limits from names.
pub(crate) mod picture;

use serde_json::Value;
use std::{
    fs::File,
    io::{self, BufReader, Read},
    path::Path,
};

const MAX_METADATA: u64 = 16 * 1024 * 1024;
const MAX_ITEMS: u64 = 1_000_000;
const MAX_TOKENS: u64 = 9_007_199_254_740_991; // Exact across the JSON/JS boundary.

pub(crate) fn read_context_length(path: &Path) -> Option<u64> {
    if path.is_dir() {
        let value = read_mlx_config(path)?;
        return config_context(&value);
    }
    if !path.extension()?.eq_ignore_ascii_case("gguf") {
        return None;
    }
    let file = File::open(path).ok()?;
    gguf_metadata(BufReader::new(file.take(MAX_METADATA)), false)
        .ok()?
        .0
}

/// A complete, bounded metadata read for model-dependent placement checks.
/// Unlike best-effort context display, duplicate placement facts are ambiguous.
pub(crate) fn read_gguf_layer_count(path: &Path) -> io::Result<u32> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
    {
        return Err(invalid());
    }
    let file = File::open(path)?;
    gguf_layers(BufReader::new(file.take(MAX_METADATA)))
}

fn gguf_layers(mut r: impl Read) -> io::Result<u32> {
    if bytes::<4>(&mut r)? != *b"GGUF" || !matches!(u32_value(&mut r)?, 2 | 3) {
        return Err(invalid());
    }
    let _tensors = u64_value(&mut r)?;
    let count = u64_value(&mut r)?;
    if count > MAX_ITEMS {
        return Err(invalid());
    }
    let mut architecture = None;
    let mut layers = std::collections::BTreeMap::new();
    for _ in 0..count {
        let key = string(&mut r)?;
        if key.contains('\0') {
            return Err(invalid());
        }
        let kind = u32_value(&mut r)?;
        if key == "general.architecture" {
            if architecture.is_some() || kind != 8 {
                return Err(invalid());
            }
            let value = string(&mut r)?;
            if value.is_empty() || value.contains('\0') {
                return Err(invalid());
            }
            architecture = Some(value);
        } else if key.ends_with(".block_count") {
            let value = match kind {
                4 => u32_value(&mut r)? as u64,
                10 => u64_value(&mut r)?,
                _ => return Err(invalid()),
            };
            if layers.insert(key, value).is_some() {
                return Err(invalid());
            }
        } else {
            skip_value(&mut r, kind)?;
        }
    }
    let key = format!("{}.block_count", architecture.ok_or_else(invalid)?);
    layers
        .get(&key)
        .copied()
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or_else(invalid)
}

pub(crate) fn read_gguf_kv_bytes_per_token(path: &Path) -> Option<u64> {
    if !path.extension()?.eq_ignore_ascii_case("gguf") {
        return None;
    }
    let file = File::open(path).ok()?;
    gguf_metadata(BufReader::new(file.take(MAX_METADATA)), true)
        .ok()?
        .1
}

// Full-attention architectures only. Hybrid/MLA/windowed models need different accounting.
fn gguf_kv(arch: &str, fields: &std::collections::BTreeMap<String, u64>) -> Option<u64> {
    if !matches!(arch, "llama" | "qwen2" | "qwen3") {
        return None;
    }
    let get = |key: &str| {
        fields
            .get(&format!("{arch}.{key}"))
            .copied()
            .filter(|v| *v > 0)
    };
    let head_dim = || {
        let embedding = get("embedding_length")?;
        let heads = get("attention.head_count")?;
        (embedding % heads == 0).then_some(embedding / heads)
    };
    let key = get("attention.key_length").or_else(head_dim)?;
    let value = get("attention.value_length").or_else(head_dim)?;
    get("block_count")?
        .checked_mul(get("attention.head_count_kv")?)?
        .checked_mul(key.checked_add(value)?)?
        .checked_mul(2)
}

/// Python-generated configs sometimes contain non-JSON NaN/Infinity values.
/// Only replace complete unquoted literals; strings and other syntax stay intact.
pub(crate) fn read_mlx_config(path: &Path) -> Option<Value> {
    let file = File::open(path.join("config.json")).ok()?;
    let mut text = String::new();
    file.take(1024 * 1024 + 1).read_to_string(&mut text).ok()?;
    if text.len() > 1024 * 1024 {
        return None;
    }
    parse_config(&text)
}

fn parse_config(text: &str) -> Option<Value> {
    let source = text.as_bytes();
    let mut normalized = Vec::with_capacity(source.len());
    let mut quoted = false;
    let mut escaped = false;
    let mut i = 0;
    while i < source.len() {
        let ch = source[i];
        if quoted {
            if escaped {
                escaped = false;
            } else if ch == b'\\' {
                escaped = true;
            } else if ch == b'"' {
                quoted = false;
            }
        } else if ch == b'"' {
            quoted = true;
        } else if i == 0
            || matches!(
                source[i - 1],
                b':' | b',' | b'[' | b' ' | b'\n' | b'\r' | b'\t'
            )
        {
            let literal = [b"-Infinity".as_slice(), b"Infinity", b"NaN"]
                .into_iter()
                .find(|literal| {
                    let end = i + literal.len();
                    source.get(i..end) == Some(*literal)
                        && (end == source.len()
                            || matches!(
                                source[end],
                                b',' | b']' | b'}' | b' ' | b'\n' | b'\r' | b'\t'
                            ))
                });
            if let Some(literal) = literal {
                normalized.extend_from_slice(b"null");
                i += literal.len();
                continue;
            }
        }
        normalized.push(ch);
        i += 1;
    }
    serde_json::from_slice(&normalized).ok()
}

fn valid(value: u64) -> Option<u64> {
    (value > 0 && value <= MAX_TOKENS).then_some(value)
}

fn config_context(value: &Value) -> Option<u64> {
    // Multimodal models keep their language-model limit under text_config.
    let text = value.get("text_config").unwrap_or(value);
    [
        "max_position_embeddings",
        "n_positions",
        "max_seq_len",
        "seq_length",
    ]
    .iter()
    .find_map(|key| text.get(key)?.as_u64().and_then(valid))
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "unsupported model metadata")
}
fn bytes<const N: usize>(r: &mut impl Read) -> io::Result<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b)?;
    Ok(b)
}
fn u32_value(r: &mut impl Read) -> io::Result<u32> {
    Ok(u32::from_le_bytes(bytes(r)?))
}
fn u64_value(r: &mut impl Read) -> io::Result<u64> {
    Ok(u64::from_le_bytes(bytes(r)?))
}
fn string(r: &mut impl Read) -> io::Result<String> {
    let len = u64_value(r)?;
    if len > 4096 {
        return Err(invalid());
    }
    let mut b = vec![0; len as usize];
    r.read_exact(&mut b)?;
    String::from_utf8(b).map_err(|_| invalid())
}
fn skip_bytes(r: &mut impl Read, len: u64) -> io::Result<()> {
    if len > MAX_METADATA {
        return Err(invalid());
    }
    if io::copy(&mut r.take(len), &mut io::sink())? != len {
        return Err(invalid());
    }
    Ok(())
}
fn skip_value(r: &mut impl Read, kind: u32) -> io::Result<()> {
    match kind {
        0 | 1 | 7 => skip_bytes(r, 1),
        2 | 3 => skip_bytes(r, 2),
        4..=6 => skip_bytes(r, 4),
        10..=12 => skip_bytes(r, 8),
        8 => {
            let len = u64_value(r)?;
            skip_bytes(r, len)
        }
        9 => {
            let element = u32_value(r)?;
            let count = u64_value(r)?;
            if count > MAX_ITEMS || element == 9 {
                return Err(invalid());
            }
            for _ in 0..count {
                skip_value(r, element)?;
            }
            Ok(())
        }
        _ => Err(invalid()),
    }
}

// GGUF v2/v3 little-endian metadata layout:
// https://github.com/ggml-org/ggml/blob/master/docs/gguf.md
fn gguf_metadata(mut r: impl Read, include_kv: bool) -> io::Result<(Option<u64>, Option<u64>)> {
    if bytes::<4>(&mut r)? != *b"GGUF" {
        return Err(invalid());
    }
    if !matches!(u32_value(&mut r)?, 2 | 3) {
        return Err(invalid());
    }
    let _tensors = u64_value(&mut r)?;
    let count = u64_value(&mut r)?;
    if count > MAX_ITEMS {
        return Err(invalid());
    }
    let mut architecture = None;
    let mut contexts = std::collections::BTreeMap::new();
    for _ in 0..count {
        let key = string(&mut r)?;
        let kind = u32_value(&mut r)?;
        if key == "general.architecture" && kind == 8 {
            architecture = Some(string(&mut r)?);
        } else if matches!(kind, 4 | 10) {
            let value = if kind == 4 {
                u32_value(&mut r)? as u64
            } else {
                u64_value(&mut r)?
            };
            if let Some(value) = valid(value) {
                contexts.insert(key, value);
            }
        } else {
            skip_value(&mut r, kind)?;
        }
        if let Some(arch) = &architecture {
            if let Some(value) = contexts.get(&format!("{arch}.context_length")) {
                if !include_kv {
                    return Ok((Some(*value), None));
                }
            }
        }
    }
    let context = architecture
        .as_ref()
        .and_then(|arch| contexts.get(&format!("{arch}.context_length")))
        .copied();
    let kv = architecture
        .as_ref()
        .and_then(|arch| gguf_kv(arch, &contexts));
    Ok((context, kv))
}

#[cfg(test)]
fn gguf_context(r: impl Read) -> io::Result<Option<u64>> {
    gguf_metadata(r, false).map(|m| m.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn python_nonfinite_literals_do_not_hide_context_or_modify_strings() {
        let parsed = parse_config(r#"{"max_position_embeddings":262144,"limits":[0.0,Infinity,-Infinity,NaN],"label":"Infinity NaN \"inside\""}"#).unwrap();
        assert_eq!(config_context(&parsed), Some(262144));
        assert_eq!(parsed["limits"], json!([0.0, null, null, null]));
        assert_eq!(parsed["label"], "Infinity NaN \"inside\"");
        assert!(parse_config(r#"{"value":InfinityBad}"#).is_none());
        assert!(parse_config(r#"{"max_position_embeddings":NaN}"#)
            .and_then(|v| config_context(&v))
            .is_none());
    }

    #[test]
    fn config_uses_language_limit_not_vision_or_rope_multiplier() {
        assert_eq!(
            config_context(
                &json!({"max_position_embeddings": 42, "text_config": {"max_position_embeddings": 10485760, "rope_scaling": {"factor": 16}}})
            ),
            Some(10485760)
        );
        assert_eq!(
            config_context(&json!({"max_position_embeddings": 131072})),
            Some(131072)
        );
        assert_eq!(config_context(&json!({"n_positions": 2048})), Some(2048));
        for bad in [
            json!(0),
            json!(-1),
            json!(1.5),
            json!("4096"),
            json!(u64::MAX),
        ] {
            assert_eq!(
                config_context(&json!({"max_position_embeddings": bad})),
                None
            );
        }
        assert_eq!(
            config_context(&json!({"vision_config": {"max_position_embeddings": 1024}})),
            None
        );
    }
    fn str_bytes(s: &str) -> Vec<u8> {
        [
            (s.len() as u64).to_le_bytes().to_vec(),
            s.as_bytes().to_vec(),
        ]
        .concat()
    }
    fn entry(key: &str, kind: u32, value: Vec<u8>) -> Vec<u8> {
        [str_bytes(key), kind.to_le_bytes().to_vec(), value].concat()
    }
    fn fixture(entries: Vec<Vec<u8>>) -> Vec<u8> {
        [
            b"GGUF".to_vec(),
            3u32.to_le_bytes().to_vec(),
            0u64.to_le_bytes().to_vec(),
            (entries.len() as u64).to_le_bytes().to_vec(),
            entries.concat(),
        ]
        .concat()
    }
    #[test]
    fn placement_layers_require_complete_unambiguous_architecture_metadata() {
        let entries = || {
            vec![
                entry("llama.block_count", 4, 32u32.to_le_bytes().to_vec()),
                entry("general.architecture", 8, str_bytes("llama")),
            ]
        };
        let data = fixture(entries());
        assert_eq!(gguf_layers(data.as_slice()).unwrap(), 32);
        for end in 0..data.len() {
            assert!(gguf_layers(&data[..end]).is_err());
        }
        for duplicate in [
            entry("general.architecture", 8, str_bytes("llama")),
            entry("llama.block_count", 4, 32u32.to_le_bytes().to_vec()),
        ] {
            let mut rows = entries();
            rows.push(duplicate);
            assert!(gguf_layers(fixture(rows).as_slice()).is_err());
        }
        assert!(gguf_layers(
            fixture(vec![
                entry("general.architecture", 8, str_bytes("llama")),
                entry("other.block_count", 4, 32u32.to_le_bytes().to_vec())
            ])
            .as_slice()
        )
        .is_err());
        assert!(gguf_layers(
            fixture(vec![
                entry("general.architecture", 8, str_bytes("llama")),
                entry("llama.block_count", 4, 0u32.to_le_bytes().to_vec())
            ])
            .as_slice()
        )
        .is_err());
    }

    #[test]
    fn placement_metadata_rejects_nul_identifiers_without_scanning_token_values() {
        for rows in [
            vec![
                entry("general.architecture", 8, str_bytes("llama\0other")),
                entry("llama.block_count", 4, 1u32.to_le_bytes().to_vec()),
                entry("llama\0other.block_count", 4, 32u32.to_le_bytes().to_vec()),
            ],
            vec![
                entry("general.architecture", 8, str_bytes("llama")),
                entry("llama.block_count", 4, 32u32.to_le_bytes().to_vec()),
                entry("llama.block_count\0other", 4, 1u32.to_le_bytes().to_vec()),
            ],
        ] {
            assert!(gguf_layers(fixture(rows).as_slice()).is_err());
        }
        let rows = vec![
            entry("general.architecture", 8, str_bytes("llama")),
            entry("llama.block_count", 4, 32u32.to_le_bytes().to_vec()),
            entry(
                "tokenizer.ggml.tokens",
                9,
                [
                    8u32.to_le_bytes().to_vec(),
                    1u64.to_le_bytes().to_vec(),
                    str_bytes("a\0b"),
                ]
                .concat(),
            ),
        ];
        assert_eq!(gguf_layers(fixture(rows).as_slice()).unwrap(), 32);
    }

    #[test]
    fn gguf_selects_architecture_and_skips_arrays_in_any_key_order() {
        let data = fixture(vec![
            entry("vision.context_length", 4, 512u32.to_le_bytes().to_vec()),
            entry(
                "tokenizer.ggml.tokens",
                9,
                [
                    8u32.to_le_bytes().to_vec(),
                    2u64.to_le_bytes().to_vec(),
                    str_bytes("a"),
                    str_bytes("b"),
                ]
                .concat(),
            ),
            entry("llama.context_length", 10, 131072u64.to_le_bytes().to_vec()),
            entry("general.architecture", 8, str_bytes("llama")),
        ]);
        assert_eq!(gguf_context(data.as_slice()).unwrap(), Some(131072));
        for end in 0..data.len() {
            assert!(gguf_context(&data[..end]).is_err());
        }
    }
    #[test]
    fn gguf_kv_uses_grouped_heads_and_checked_dimensions() {
        let mut fields = std::collections::BTreeMap::from([
            ("llama.block_count".into(), 32),
            ("llama.attention.head_count_kv".into(), 8),
            ("llama.attention.head_count".into(), 32),
            ("llama.embedding_length".into(), 4096),
        ]);
        assert_eq!(gguf_kv("llama", &fields), Some(131072));
        assert_eq!(gguf_kv("mamba", &fields), None);
        fields.insert("llama.attention.key_length".into(), 64);
        fields.insert("llama.attention.value_length".into(), 128);
        assert_eq!(gguf_kv("llama", &fields), Some(98304));
        fields.insert("llama.block_count".into(), u64::MAX);
        assert_eq!(gguf_kv("llama", &fields), None);
        fields.remove("llama.attention.head_count_kv");
        assert_eq!(gguf_kv("llama", &fields), None);
    }

    #[test]
    fn gguf_explicit_head_dimensions_override_earlier_fallback_fields() {
        let mut entries = vec![entry("general.architecture", 8, str_bytes("qwen3"))];
        for (key, value) in [
            ("context_length", 40960),
            ("block_count", 48),
            ("attention.head_count_kv", 4),
            ("attention.head_count", 32),
            ("embedding_length", 2048),
            ("attention.key_length", 128),
            ("attention.value_length", 128),
        ] {
            entries.push(entry(
                &format!("qwen3.{key}"),
                4,
                (value as u32).to_le_bytes().to_vec(),
            ));
        }
        assert_eq!(
            gguf_metadata(fixture(entries).as_slice(), true).unwrap(),
            (Some(40960), Some(98304))
        );
    }

    #[test]
    fn malformed_and_missing_metadata_are_unknown() {
        assert_eq!(gguf_context(fixture(vec![]).as_slice()).unwrap(), None);
        for entry in [
            entry(
                "x",
                9,
                [9u32.to_le_bytes().to_vec(), 1u64.to_le_bytes().to_vec()].concat(),
            ),
            entry("x", 8, u64::MAX.to_le_bytes().to_vec()),
            entry("x", 99, vec![]),
        ] {
            assert!(gguf_context(fixture(vec![entry]).as_slice()).is_err());
        }
        assert!(gguf_context(b"GGUF\x01\0\0\0".as_slice()).is_err());
    }
}
