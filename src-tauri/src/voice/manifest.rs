//! Pinned model manifest: official Hugging Face repo, fixed commit, SHA-256 per file.

/// Directory (inside `models_dir`) that holds the model; also the model id the worker loads.
pub const MODEL_DIR: &str = "whisper-base";

/// Official repo at a pinned commit: `Xenova/whisper-base` (ONNX export of openai/whisper-base).
pub const BASE_URL: &str =
    "https://huggingface.co/Xenova/whisper-base/resolve/64da57285918e20ea79ea5c88eed7197933abaa8";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFile {
    /// Relative path inside the repo and inside `models_dir/whisper-base/`.
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

fn f(path: &str, size: u64, sha256: &str) -> ModelFile {
    ModelFile {
        path: path.into(),
        size,
        sha256: sha256.into(),
    }
}

/// Quantized (q8) Whisper base: ~83 MB in total.
pub fn default_files() -> Vec<ModelFile> {
    vec![
        f(
            "config.json",
            2248,
            "d1d347fdb422e6347c2f843a90d375aa67ea3f4b3e20d2c3075f9a9f6243685b",
        ),
        f(
            "generation_config.json",
            3776,
            "3bba359e33fdd6dc1c10f71846a477d339b0242f462f70ea1dd73274caa38d05",
        ),
        f(
            "preprocessor_config.json",
            339,
            "a6a76d28c93edb273669eb9e0b0636a2bddbb1272c3261e47b7ca6dfdbac1b8d",
        ),
        f(
            "tokenizer.json",
            2480466,
            "27fc476bfe7f17299480be2273fc0608e4d5a99aba2ab5dec5374b4482d1a566",
        ),
        f(
            "tokenizer_config.json",
            282683,
            "2a4c4281cf9f51ac6ccc406fdc711a087afe6530f671fa7b80953edc498275ce",
        ),
        f(
            "onnx/encoder_model_quantized.onnx",
            23200850,
            "3e345e977b55620a37c0c2b2af0644e019afdfad562dcf71eb929bb7274285f9",
        ),
        f(
            "onnx/decoder_model_merged_quantized.onnx",
            53707539,
            "a6beb6baabb66f00b6a686d828c95ffca6146d51900cbad0266cad38f64cf861",
        ),
    ]
}
