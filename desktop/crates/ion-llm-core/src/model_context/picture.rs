//! What a GGUF header tells of a picture file (a multimodal projector,
//! llama-server's `--mmproj`): whether the file is one, whether all of it is
//! there, and the width of what it hands the model. llama-server b12110
//! compares that width with the model's own and stops when they differ
//! (`mtmd.cpp`), after it has loaded the model.
use super::{bytes, invalid, skip_value, string, u32_value, u64_value, MAX_ITEMS, MAX_METADATA};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;

/// A GGUF file by its header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Gguf {
    /// It does not start as a GGUF file does.
    Not,
    /// The file ends before what its header says it holds.
    CutOff,
    /// ion cannot read this header, which does not mean the engine cannot.
    Unclear,
    Read(Facts),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    /// It turns pictures into input for a model.
    pub(crate) pictures: bool,
    /// It does so for sound, or makes sound.
    pub(crate) sound: bool,
    /// The kind of projector, as the engine names it.
    pub(crate) kind: Option<String>,
    /// The values one input position holds: what a projector gives and what a
    /// model takes. None when ion cannot tell.
    pub(crate) width: Option<u64>,
}

/// Counts what is read, so an error at the end of the file is told from one
/// inside it.
struct Counted<R> {
    inner: R,
    at: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.at += read as u64;
        Ok(read)
    }
}

/// Reads the header of the file at `path`. An error is one of the file
/// system; everything about the content is in the answer.
pub(crate) fn read(path: &Path) -> io::Result<Gguf> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    let length = meta.len();
    let mut reader = Counted {
        inner: BufReader::new(file.take(MAX_METADATA)),
        at: 0,
    };
    let mut start = [0; 4];
    match reader.read_exact(&mut start) {
        Ok(()) if start == *b"GGUF" => {}
        Err(error) if error.kind() != io::ErrorKind::UnexpectedEof => return Err(error),
        _ => return Ok(Gguf::Not),
    }
    match header(&mut reader) {
        Ok((_, needed)) if length < needed => Ok(Gguf::CutOff),
        Ok((facts, _)) => Ok(Gguf::Read(facts)),
        Err(_) if reader.at >= length => Ok(Gguf::CutOff),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
            ) =>
        {
            Ok(Gguf::Unclear)
        }
        Err(error) => Err(error),
    }
}

/// The header after its first four bytes, and the bytes the file needs for
/// what a projector's header lists. A model's tensors are not looked at.
fn header(r: &mut Counted<impl Read>) -> io::Result<(Facts, u64)> {
    if !matches!(u32_value(r)?, 2 | 3) {
        return Err(invalid());
    }
    let tensor_count = u64_value(r)?;
    let count = u64_value(r)?;
    if count > MAX_ITEMS || tensor_count > MAX_ITEMS {
        return Err(invalid());
    }
    let mut texts: HashMap<String, String> = HashMap::new();
    let mut numbers: HashMap<String, u64> = HashMap::new();
    let mut on = Vec::new();
    for _ in 0..count {
        let key = string(r)?;
        match (u32_value(r)?, key.as_str()) {
            (8, "general.architecture" | "clip.projector_type" | "clip.vision.projector_type") => {
                let value = string(r)?;
                texts.insert(key, value);
            }
            (4, _) => {
                let value = u32_value(r)?.into();
                numbers.insert(key, value);
            }
            (7, _) => {
                if bytes::<1>(r)? != [0] {
                    on.push(key);
                }
            }
            (kind, _) => skip_value(r, kind)?,
        }
    }
    let has = |encoder: &str| on.iter().any(|key| key == encoder);
    let mut facts = Facts {
        pictures: has("clip.has_vision_encoder"),
        sound: has("clip.has_audio_encoder") || has("clip.has_gen_audio_encoder"),
        ..Facts::default()
    };
    if !facts.pictures && !facts.sound {
        facts.width = texts
            .get("general.architecture")
            .and_then(|architecture| model_width(architecture, &numbers));
        return Ok((facts, 0));
    }
    // The first of the two that is there and not empty counts.
    facts.kind = ["clip.projector_type", "clip.vision.projector_type"]
        .iter()
        .filter_map(|key| texts.remove(*key))
        .find(|kind| !kind.is_empty());
    let alignment = match numbers.get("general.alignment") {
        None => 32,
        Some(&given) if given.is_power_of_two() => given,
        Some(_) => return Err(invalid()),
    };
    let mut shapes = HashMap::new();
    let mut end = 0;
    for _ in 0..tensor_count {
        let name = string(r)?;
        let dimensions = u32_value(r)?;
        if dimensions > 4 {
            return Err(invalid());
        }
        let mut shape = [1u64; 4];
        for size in shape.iter_mut().take(dimensions as usize) {
            *size = u64_value(r)?;
        }
        let bytes = tensor_bytes(u32_value(r)?, shape).ok_or_else(invalid)?;
        let offset = u64_value(r)?;
        end = end.max(offset.checked_add(bytes).ok_or_else(invalid)?);
        shapes.insert(name, shape);
    }
    if facts.pictures {
        facts.width = facts
            .kind
            .as_deref()
            .and_then(|kind| projector_width(kind, &shapes));
    }
    let needed =
        r.at.checked_next_multiple_of(alignment)
            .and_then(|data| data.checked_add(end))
            .ok_or_else(invalid)?;
    Ok((facts, needed))
}

/// The bytes of a tensor: those of its type for the types projectors come in,
/// and at least none for any other.
fn tensor_bytes(kind: u32, shape: [u64; 4]) -> Option<u64> {
    let (block, size) = match kind {
        0 | 26 => (1, 4), // F32, I32
        1 | 30 => (1, 2), // F16, BF16
        2 => (32, 18),    // Q4_0
        3 => (32, 20),    // Q4_1
        6 => (32, 22),    // Q5_0
        7 => (32, 24),    // Q5_1
        8 => (32, 34),    // Q8_0
        10 => (256, 84),  // Q2_K
        11 => (256, 110), // Q3_K
        12 => (256, 144), // Q4_K
        13 => (256, 176), // Q5_K
        14 => (256, 210), // Q6_K
        _ => return Some(0),
    };
    shape
        .iter()
        .try_fold(1u64, |all, side| all.checked_mul(*side))
        .and_then(|values| (values / block).checked_mul(size))
}

/// `llama_model_n_embd_inp`. Architectures that derive it from anything but
/// these two values are left out.
fn model_width(architecture: &str, numbers: &HashMap<String, u64>) -> Option<u64> {
    if matches!(architecture, "gemma4-assistant" | "dflash" | "eagle3")
        || architecture.starts_with("granite")
    {
        return None;
    }
    let number = |key: &str| numbers.get(&format!("{architecture}.{key}")).copied();
    // Qwen3-VL's pictures also go to its first layers, in one wider input.
    let layers = match architecture {
        "qwen3vl" | "qwen3vlmoe" => number("n_deepstack_layers").unwrap_or(0),
        _ => 0,
    };
    number("embedding_length")
        .filter(|width| *width > 0)?
        .checked_mul(layers.checked_add(1)?)
}

/// `clip_n_mmproj_embd` for the kinds whose tensors ion knows.
/// `clip.vision.projection_dim` does not serve: older files hold another
/// value there, and the engine does not read it for these.
fn projector_width(kind: &str, shapes: &HashMap<String, [u64; 4]>) -> Option<u64> {
    let side = |tensor: &str, side: usize| shapes.get(tensor).map(|shape| shape[side]);
    match kind {
        "mlp" if shapes.contains_key("mm.3.weight") => side("mm.3.bias", 0),
        "mlp" | "phi4" | "pixtral" | "lightonocr" | "dots_ocr" | "lfm2" | "kimivl"
        | "paddleocr" | "kimik25" | "yasa2" | "deepseek4v" | "cohere2v" => side("mm.2.weight", 1),
        "qwen2vl_merger" | "qwen2.5vl_merger" | "qwen2.5o" | "exaone4_5" | "youtuvl" | "lfm3vl" => {
            side("mm.2.bias", 0)
        }
        "qwen3vl_merger" => {
            let layers = shapes
                .keys()
                .filter(|name| name.starts_with("v.deepstack.") && name.ends_with(".fc1.weight"))
                .count() as u64;
            side("mm.2.bias", 0)?.checked_mul(layers + 1)
        }
        "gemma3" | "gemma3nv" => side("mm.input_projection.weight", 0),
        "gemma4v" | "gemma4uv" => side("mm.input_projection.weight", 1),
        "idefics3" | "llama4" | "deepseekocr" => side("mm.model.fc.weight", 1),
        "internvl" | "nemotron_v2_vl" => side("mm.model.mlp.3.weight", 1),
        "glm4v" => side("mm.down.weight", 1),
        "resampler" => side("resampler.proj.weight", 0),
        _ => None,
    }
}

/// Small GGUF files for tests, here and where picture files are used.
#[cfg(test)]
pub(crate) mod fixtures {
    fn text(value: &str) -> Vec<u8> {
        [&(value.len() as u64).to_le_bytes()[..], value.as_bytes()].concat()
    }

    pub(crate) enum Value<'a> {
        Text(&'a str),
        Number(u32),
        On,
    }

    /// A GGUF file with `values` and the 32-bit float `tensors`, each with its shape.
    pub(crate) fn gguf(values: &[(&str, Value)], tensors: &[(&str, &[u64])]) -> Vec<u8> {
        let mut file = b"GGUF".to_vec();
        file.extend(3u32.to_le_bytes());
        file.extend((tensors.len() as u64).to_le_bytes());
        file.extend((values.len() as u64).to_le_bytes());
        for (key, value) in values {
            file.extend(text(key));
            match value {
                Value::Text(value) => {
                    file.extend(8u32.to_le_bytes());
                    file.extend(text(value));
                }
                Value::Number(value) => {
                    file.extend(4u32.to_le_bytes());
                    file.extend(value.to_le_bytes());
                }
                Value::On => {
                    file.extend(7u32.to_le_bytes());
                    file.push(1);
                }
            }
        }
        let mut offset = 0u64;
        for (name, shape) in tensors {
            file.extend(text(name));
            file.extend((shape.len() as u32).to_le_bytes());
            for side in *shape {
                file.extend(side.to_le_bytes());
            }
            file.extend(0u32.to_le_bytes());
            file.extend(offset.to_le_bytes());
            offset += (shape.iter().product::<u64>() * 4).next_multiple_of(32);
        }
        file.resize(file.len().next_multiple_of(32) + offset as usize, 0);
        file
    }

    /// A projector of the kind `gemma3` whose output is `width` values wide.
    pub(crate) fn projector(width: u64) -> Vec<u8> {
        gguf(
            &[
                ("general.architecture", Value::Text("clip")),
                ("clip.has_vision_encoder", Value::On),
                ("clip.projector_type", Value::Text("gemma3")),
            ],
            &[("mm.input_projection.weight", &[width, 2])],
        )
    }

    /// A model whose input is `width` values wide.
    pub(crate) fn model(width: u32) -> Vec<u8> {
        gguf(
            &[
                ("general.architecture", Value::Text("gemma3")),
                ("gemma3.context_length", Value::Number(4096)),
                ("gemma3.embedding_length", Value::Number(width)),
            ],
            &[("token_embd.weight", &[2, 2])],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{gguf, model, projector, Value};
    use super::*;
    use crate::commands::models::test_dirs::TempDir;

    fn of(content: &[u8]) -> Gguf {
        let dir = TempDir::new("picture-header");
        let file = dir.path().join("x.gguf");
        std::fs::write(&file, content).unwrap();
        read(&file).unwrap()
    }

    fn facts(content: &[u8]) -> Facts {
        match of(content) {
            Gguf::Read(facts) => facts,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_projector_is_told_from_a_model_and_from_any_other_file() {
        let picture = facts(&projector(8));
        assert_eq!((picture.pictures, picture.sound), (true, false));
        assert_eq!(picture.kind.as_deref(), Some("gemma3"));
        let model = facts(&model(8));
        assert_eq!(
            (model.pictures, model.sound, model.kind),
            (false, false, None)
        );
        for other in [&b""[..], b"GG", b"GGML\0\0\0\0", b"a text file"] {
            assert_eq!(of(other), Gguf::Not);
        }
        let sound = facts(&gguf(
            &[
                ("general.architecture", Value::Text("clip")),
                ("clip.has_audio_encoder", Value::On),
            ],
            &[],
        ));
        assert_eq!((sound.pictures, sound.sound), (false, true));
        // Newer files name the kind per encoder.
        let named = facts(&gguf(
            &[
                ("clip.has_vision_encoder", Value::On),
                ("clip.vision.projector_type", Value::Text("gemma4v")),
            ],
            &[("mm.input_projection.weight", &[2, 7])],
        ));
        assert_eq!(
            (named.kind.as_deref(), named.width),
            (Some("gemma4v"), Some(7))
        );
        let dir = TempDir::new("picture-header-folder");
        assert!(read(dir.path()).is_err());
        assert_eq!(
            read(&dir.path().join("none")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn a_projector_that_ends_early_anywhere_is_cut_off() {
        let whole = projector(8);
        // The fixture pads its last tensor's 64 bytes to a multiple of 32: none.
        assert!(matches!(of(&whole), Gguf::Read(_)));
        for end in 4..whole.len() {
            assert_eq!(of(&whole[..end]), Gguf::CutOff, "{end}");
        }
    }

    #[test]
    fn a_header_ion_cannot_read_is_unclear_and_not_cut_off() {
        let mut newer = projector(8);
        newer[4] = 9;
        assert_eq!(of(&newer), Gguf::Unclear);
        // A header longer than ion reads.
        let mut long = b"GGUF\x03\0\0\0".to_vec();
        long.extend(0u64.to_le_bytes());
        long.extend(2u64.to_le_bytes());
        for name in [b'a', b'b'] {
            long.extend(1u64.to_le_bytes());
            long.push(name);
            long.extend(8u32.to_le_bytes());
            long.extend((MAX_METADATA / 2 + 1).to_le_bytes());
            long.resize(long.len() + MAX_METADATA as usize / 2 + 1, b'x');
        }
        assert_eq!(of(&long), Gguf::Unclear);
    }

    /// Each kind's tensor and side as the engine reads them (`clip.cpp`, b12110).
    #[test]
    fn the_width_is_the_side_the_engine_compares() {
        let width = |kind: &str, tensors: &[(&str, &[u64])]| {
            facts(&gguf(
                &[
                    ("clip.has_vision_encoder", Value::On),
                    ("clip.projector_type", Value::Text(kind)),
                    // Not what the engine compares.
                    ("clip.vision.projection_dim", Value::Number(768)),
                ],
                tensors,
            ))
            .width
        };
        for (kind, tensor, shape) in [
            ("mlp", "mm.2.weight", &[3, 7][..]),
            ("pixtral", "mm.2.weight", &[3, 7]),
            ("qwen2.5vl_merger", "mm.2.bias", &[7]),
            ("qwen3vl_merger", "mm.2.bias", &[7]),
            ("gemma3", "mm.input_projection.weight", &[7, 3]),
            ("gemma4v", "mm.input_projection.weight", &[3, 7]),
            ("idefics3", "mm.model.fc.weight", &[3, 7]),
            ("internvl", "mm.model.mlp.3.weight", &[3, 7]),
            ("glm4v", "mm.down.weight", &[3, 7]),
            ("resampler", "resampler.proj.weight", &[7, 3]),
        ] {
            assert_eq!(width(kind, &[(tensor, shape)]), Some(7), "{kind}");
            assert_eq!(width(kind, &[("other", shape)]), None, "{kind}");
        }
        assert_eq!(width("a new kind", &[("mm.2.weight", &[3, 7])]), None);
        // The older of the two llava kinds ends in another tensor.
        let yi: &[(&str, &[u64])] = &[
            ("mm.2.weight", &[3, 5]),
            ("mm.3.weight", &[7]),
            ("mm.3.bias", &[7]),
        ];
        assert_eq!(width("mlp", yi), Some(7));
        let deep: &[(&str, &[u64])] = &[
            ("mm.2.bias", &[7]),
            ("v.deepstack.5.fc1.weight", &[2]),
            ("v.deepstack.5.fc2.weight", &[2]),
            ("v.deepstack.11.fc1.weight", &[2]),
        ];
        assert_eq!(width("qwen3vl_merger", deep), Some(21));
    }

    #[test]
    fn a_models_width_counts_the_layers_pictures_also_go_to() {
        let width = |architecture: &str, layers: Option<u32>| {
            let keys = ["embedding_length", "n_deepstack_layers"]
                .map(|key| format!("{architecture}.{key}"));
            let mut values = vec![
                ("general.architecture", Value::Text(architecture)),
                (keys[0].as_str(), Value::Number(7)),
            ];
            values.extend(layers.map(|layers| (keys[1].as_str(), Value::Number(layers))));
            facts(&gguf(&values, &[])).width
        };
        assert_eq!(width("llama", None), Some(7));
        assert_eq!(width("qwen3vl", Some(2)), Some(21));
        assert_eq!(width("qwen3vl", None), Some(7));
        for unknown in ["granite", "granitehybrid", "gemma4-assistant"] {
            assert_eq!(width(unknown, None), None, "{unknown}");
        }
    }
}
