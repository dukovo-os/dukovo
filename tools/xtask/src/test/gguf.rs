// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tiny language model in GGUF, llama.cpp's file format, which the
//! `ollama` test loads and runs (ADR 0902): Llama's architecture with two
//! blocks of 64 wide, about half a megabyte, of weights from a generator
//! with a fixed seed, so that no model is downloaded and no one's weights
//! are copied. Its tokens are the 256 bytes, which llama.cpp's
//! SentencePiece tokenizer falls back to for any text. What it writes
//! makes no sense, but it is the same every time, and it never ends its
//! text: the end token's row of the output layer is zero, and so its
//! score, which some byte's beats.

/// GGUF's types of metadata values (ggml's gguf.h).
const UINT32: u32 = 4;
const INT32: u32 = 5;
const FLOAT32: u32 = 6;
const STRING: u32 = 8;
const ARRAY: u32 = 9;

/// ggml's type of a tensor of 32-bit floats.
const GGML_F32: u32 = 0;

/// The alignment of the tensors' data, GGUF's default.
const ALIGNMENT: usize = 32;

/// The model's width, its feed-forward network's, its blocks, its
/// attention heads (each 16 wide, with as many for keys and values), and
/// the longest context it takes.
const EMBEDDING: u64 = 64;
const FEED_FORWARD: u64 = 128;
const BLOCKS: u64 = 2;
const HEADS: u32 = 4;
const CONTEXT: u32 = 128;

/// The special tokens, 0 to 2, before the 256 bytes': unknown, beginning
/// of text and end of text.
const SPECIAL: [&str; 3] = ["<unk>", "<s>", "</s>"];

/// llama.cpp's token types: a control token, and a byte.
const CONTROL: i32 = 3;
const BYTE: i32 = 6;

/// A metadata value.
enum Value {
    U32(u32),
    F32(f32),
    Text(&'static str),
    Texts(Vec<String>),
    F32s(Vec<f32>),
    I32s(Vec<i32>),
}

/// The weights' generator: SplitMix64, with a fixed seed.
struct Weights(u64);

impl Weights {
    /// The next weight, from -1 to 1.
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        // The top 24 bits, which an f32 holds exactly.
        let unit = (z >> 40) as f32 / (1u32 << 24) as f32;
        unit * 2.0 - 1.0
    }

    /// `n` weights.
    fn take(&mut self, n: u64) -> Vec<f32> {
        (0..n).map(|_| self.next()).collect()
    }
}

/// The file.
pub fn tiny_llama() -> Vec<u8> {
    let tokens: Vec<String> = SPECIAL
        .iter()
        .map(ToString::to_string)
        .chain((0..=255u8).map(|byte| format!("<0x{byte:02X}>")))
        .collect();
    let vocabulary = tokens.len() as u64;
    let types: Vec<i32> = (0..tokens.len()).map(|i| if i < 3 { CONTROL } else { BYTE }).collect();
    let metadata = [
        ("general.architecture", Value::Text("llama")),
        ("general.name", Value::Text("tiny")),
        ("general.file_type", Value::U32(0)),
        ("llama.context_length", Value::U32(CONTEXT)),
        ("llama.embedding_length", Value::U32(EMBEDDING as u32)),
        ("llama.block_count", Value::U32(BLOCKS as u32)),
        ("llama.feed_forward_length", Value::U32(FEED_FORWARD as u32)),
        ("llama.attention.head_count", Value::U32(HEADS)),
        ("llama.attention.head_count_kv", Value::U32(HEADS)),
        ("llama.attention.layer_norm_rms_epsilon", Value::F32(1e-5)),
        ("llama.rope.dimension_count", Value::U32(EMBEDDING as u32 / HEADS)),
        ("tokenizer.ggml.model", Value::Text("llama")),
        ("tokenizer.ggml.tokens", Value::Texts(tokens)),
        ("tokenizer.ggml.scores", Value::F32s(vec![0.0; vocabulary as usize])),
        ("tokenizer.ggml.token_type", Value::I32s(types)),
        ("tokenizer.ggml.unknown_token_id", Value::U32(0)),
        ("tokenizer.ggml.bos_token_id", Value::U32(1)),
        ("tokenizer.ggml.eos_token_id", Value::U32(2)),
    ];

    let mut weights = Weights(0x0dd5_eed0_11a3_a000);
    let ones = |n: u64| vec![1.0f32; n as usize];
    let mut tensors: Vec<(String, Vec<u64>, Vec<f32>)> = vec![
        (
            "token_embd.weight".into(),
            vec![EMBEDDING, vocabulary],
            weights.take(EMBEDDING * vocabulary),
        ),
        ("output_norm.weight".into(), vec![EMBEDDING], ones(EMBEDDING)),
    ];
    // The special tokens' rows of the output layer are zero: their score
    // is 0, below the best byte's.
    let mut output = weights.take(EMBEDDING * vocabulary);
    output[..(SPECIAL.len() as u64 * EMBEDDING) as usize].fill(0.0);
    tensors.push(("output.weight".into(), vec![EMBEDDING, vocabulary], output));
    for block in 0..BLOCKS {
        let square = [EMBEDDING, EMBEDDING];
        let up = [EMBEDDING, FEED_FORWARD];
        let mut add = |name: &str, dims: &[u64], data: Vec<f32>| {
            tensors.push((format!("blk.{block}.{name}.weight"), dims.to_vec(), data));
        };
        add("attn_norm", &[EMBEDDING], ones(EMBEDDING));
        for name in ["attn_q", "attn_k", "attn_v", "attn_output"] {
            add(name, &square, weights.take(EMBEDDING * EMBEDDING));
        }
        add("ffn_norm", &[EMBEDDING], ones(EMBEDDING));
        add("ffn_gate", &up, weights.take(EMBEDDING * FEED_FORWARD));
        add("ffn_up", &up, weights.take(EMBEDDING * FEED_FORWARD));
        add("ffn_down", &[FEED_FORWARD, EMBEDDING], weights.take(EMBEDDING * FEED_FORWARD));
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"GGUF");
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&(tensors.len() as u64).to_le_bytes());
    out.extend_from_slice(&(metadata.len() as u64).to_le_bytes());
    for (key, value) in &metadata {
        text(&mut out, key);
        put(&mut out, value);
    }
    let mut offset = 0usize;
    for (name, dims, data) in &tensors {
        text(&mut out, name);
        out.extend_from_slice(&(dims.len() as u32).to_le_bytes());
        for dim in dims {
            out.extend_from_slice(&dim.to_le_bytes());
        }
        out.extend_from_slice(&GGML_F32.to_le_bytes());
        out.extend_from_slice(&(offset as u64).to_le_bytes());
        offset = (offset + data.len() * 4).next_multiple_of(ALIGNMENT);
    }
    for (_, _, data) in &tensors {
        out.resize(out.len().next_multiple_of(ALIGNMENT), 0);
        for weight in data {
            out.extend_from_slice(&weight.to_le_bytes());
        }
    }
    out
}

/// Writes a GGUF string: its length, then its bytes.
fn text(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u64).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

/// Writes a metadata value, after its type.
fn put(out: &mut Vec<u8>, value: &Value) {
    let array = |out: &mut Vec<u8>, kind: u32, n: usize| {
        out.extend_from_slice(&ARRAY.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&(n as u64).to_le_bytes());
    };
    match value {
        Value::U32(n) => {
            out.extend_from_slice(&UINT32.to_le_bytes());
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::F32(x) => {
            out.extend_from_slice(&FLOAT32.to_le_bytes());
            out.extend_from_slice(&x.to_le_bytes());
        }
        Value::Text(s) => {
            out.extend_from_slice(&STRING.to_le_bytes());
            text(out, s);
        }
        Value::Texts(items) => {
            array(out, STRING, items.len());
            for item in items {
                text(out, item);
            }
        }
        Value::F32s(items) => {
            array(out, FLOAT32, items.len());
            for item in items {
                out.extend_from_slice(&item.to_le_bytes());
            }
        }
        Value::I32s(items) => {
            array(out, INT32, items.len());
            for item in items {
                out.extend_from_slice(&item.to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_is_the_same_every_time_and_about_half_a_megabyte() {
        let model = tiny_llama();
        assert_eq!(model, tiny_llama());
        assert!(model.starts_with(b"GGUF\x03\0\0\0"));
        // 21 tensors: three, and nine for each of two blocks.
        assert_eq!(model[8..16], 21u64.to_le_bytes());
        assert!((400_000..600_000).contains(&model.len()), "{}", model.len());
        assert_eq!(model.len() % ALIGNMENT, 0);
    }

    #[test]
    fn weights_are_between_minus_one_and_one() {
        let mut weights = Weights(1);
        assert!(weights.take(10_000).iter().all(|w| (-1.0..1.0).contains(w)));
    }
}
