//! Conservative, unquantized KV-cache sizing for supported MLX architectures.
//! This is an estimate, not an engine allocation or a launch limit. In particular,
//! Scout's chunked caches are counted as full caches, and fixed hybrid state is
//! covered by the UI's runtime reserve rather than a per-token charge.
//! Cache layouts verified against the installed MLX implementation and upstream:
//! https://github.com/ml-explore/mlx-lm/blob/main/mlx_lm/models/nemotron_h.py
//! https://github.com/ml-explore/mlx-lm/blob/main/mlx_lm/models/llama4.py
use serde_json::Value;
use std::path::Path;

pub(crate) fn mlx_kv_bytes_per_token(path: &Path) -> Option<u64> {
    let config = crate::model_context::read_mlx_config(path)?;
    kv_bytes_per_token(&config)
}

fn positive(config: &Value, key: &str) -> Option<u64> {
    config.get(key)?.as_u64().filter(|n| *n > 0)
}

fn kv_bytes_per_token(config: &Value) -> Option<u64> {
    let config = config.get("text_config").unwrap_or(config);
    let kind = config.get("model_type")?.as_str()?;
    let layers = match kind {
        // Mirrors mlx_lm/models/nemotron_h.py make_cache: only '*' blocks
        // grow KV state; Mamba state is fixed, and MLP/MoE have no cache.
        "nemotron_h" => {
            if let Some(pattern) = config
                .get("hybrid_override_pattern")
                .filter(|v| !v.is_null())
            {
                let blocks: Vec<&str> = if let Some(text) = pattern.as_str() {
                    if !text.chars().all(|c| matches!(c, 'M' | '*' | 'E' | '-')) {
                        return None;
                    }
                    return cache_size(config, text.chars().filter(|c| *c == '*').count() as u64);
                } else {
                    pattern
                        .as_array()?
                        .iter()
                        .map(Value::as_str)
                        .collect::<Option<_>>()?
                };
                if !blocks.iter().all(|s| matches!(*s, "M" | "*" | "E" | "-")) {
                    return None;
                }
                blocks.iter().filter(|s| **s == "*").count() as u64
            } else {
                let blocks = config.get("layers_block_type")?.as_array()?;
                if !blocks
                    .iter()
                    .all(|v| matches!(v.as_str(), Some("mamba" | "attention" | "moe" | "mlp")))
                {
                    return None;
                }
                blocks
                    .iter()
                    .filter(|v| v.as_str() == Some("attention"))
                    .count() as u64
            }
        }
        "llama" | "llama4_text" | "mistral" | "qwen2" | "qwen3" => {
            positive(config, "num_hidden_layers")?
        }
        _ => return None,
    };
    cache_size(config, layers)
}

fn cache_size(config: &Value, layers: u64) -> Option<u64> {
    if layers == 0 {
        return None;
    }
    let heads = positive(config, "num_attention_heads")?;
    let kv_heads = positive(config, "num_key_value_heads")?;
    if kv_heads > heads {
        return None;
    }
    let dim = positive(config, "head_dim").or_else(|| {
        let hidden = positive(config, "hidden_size")?;
        (hidden % heads == 0).then_some(hidden / heads)
    })?;
    let bytes = match config
        .get("torch_dtype")
        .or_else(|| config.get("dtype"))
        .and_then(Value::as_str)
    {
        Some("float32") => 4,
        Some("float16" | "bfloat16") | None => 2,
        _ => return None,
    };
    layers
        .checked_mul(kv_heads)?
        .checked_mul(dim)?
        .checked_mul(2)?
        .checked_mul(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn config() -> Value {
        json!({"model_type":"llama", "num_hidden_layers":32, "num_attention_heads":32, "num_key_value_heads":8, "hidden_size":4096})
    }

    #[test]
    fn counts_attention_and_both_cache_tensors() {
        assert_eq!(kv_bytes_per_token(&config()), Some(131072));
        let mut hybrid = config();
        hybrid["model_type"] = json!("nemotron_h");
        hybrid["hybrid_override_pattern"] = json!("MEM*ME*");
        assert_eq!(kv_bytes_per_token(&hybrid), Some(8192));
        hybrid
            .as_object_mut()
            .unwrap()
            .remove("hybrid_override_pattern");
        hybrid["layers_block_type"] = json!(["mamba", "attention", "moe"]);
        assert_eq!(kv_bytes_per_token(&hybrid), Some(4096));
    }

    #[test]
    fn scout_nested_config_and_dtype() {
        let mut text = config();
        text["model_type"] = json!("llama4_text");
        text["torch_dtype"] = json!("float32");
        assert_eq!(
            kv_bytes_per_token(&json!({"text_config":text})),
            Some(262144)
        );
    }

    #[test]
    fn unknown_malformed_and_overflow_are_not_estimates() {
        for (key, value) in [
            ("model_type", json!("unknown")),
            ("num_key_value_heads", json!(0)),
            ("hidden_size", json!(4097)),
            ("num_hidden_layers", json!(u64::MAX)),
        ] {
            let mut c = config();
            c[key] = value;
            assert_eq!(kv_bytes_per_token(&c), None);
        }
    }
}
