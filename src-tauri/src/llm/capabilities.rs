//! What a model can do that the agent cares about: accepting images (S26, S28).
//! `None` means unknown: images are still sent and the provider's own error is shown.

fn has_any(m: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| m.contains(n))
}

/// Model families that read images, across providers and local runtimes.
const VISION_HINTS: &[&str] = &[
    "llava",
    "vision",
    "-vl",
    "vl:",
    "gemma3",
    "gemma-3",
    "minicpm-v",
    "moondream",
    "pixtral",
    "llama4",
    "llama-4",
    "scout",
    "maverick",
    "qwen2.5vl",
    "qwen3-vl",
    "bakllava",
];

/// Text-only families (local runtimes mostly).
const TEXT_ONLY_HINTS: &[&str] = &[
    "llama3.1",
    "llama3.3",
    "llama-3.1",
    "llama-3.3",
    "llama2",
    "codellama",
    "deepseek-r1",
    "deepseek-coder",
    "qwen2.5-coder",
    "gpt-oss",
    "phi3",
    "phi4",
    "mixtral",
    "tinyllama",
    "codestral",
];

pub fn vision_support(provider: &str, model: &str) -> Option<bool> {
    let m = model.to_lowercase();
    let m = m.strip_prefix("models/").unwrap_or(&m);
    match provider {
        "anthropic" => Some(true),
        "gemini" => Some(m.starts_with("gemini")).filter(|v| *v),
        "openai" => {
            if m.starts_with("gpt-3.5") || m == "gpt-4" || m.starts_with("gpt-4-0") {
                Some(false)
            } else if has_any(
                m,
                &[
                    "gpt-4o",
                    "gpt-4.1",
                    "gpt-4.5",
                    "gpt-4-turbo",
                    "gpt-5",
                    "gpt-6",
                ],
            ) || m.starts_with("o1")
                || m.starts_with("o3")
                || m.starts_with("o4")
            {
                Some(true)
            } else {
                None
            }
        }
        "deepseek" => {
            if m == "deepseek-flash" || m.contains("vision") {
                Some(true)
            } else if m.starts_with("deepseek") {
                Some(false)
            } else {
                None
            }
        }
        "xai" => has_any(m, &["vision", "grok-4", "grok-5"]).then_some(true),
        _ => {
            // Groq, Mistral, OpenRouter (without live data), Ollama, LM Studio, custom.
            if has_any(m, VISION_HINTS) {
                Some(true)
            } else if has_any(m, TEXT_ONLY_HINTS) {
                Some(false)
            } else {
                None
            }
        }
    }
}
