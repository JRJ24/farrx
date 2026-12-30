// Farrx local transcription worker (Whisper base, quantized, onnxruntime-node, CPU).
//
// Contract with src-tauri/src/voice:
//   node whisper.mjs <models_dir>
//   stdin : raw little-endian float32 PCM, 16 kHz mono (until EOF)
//   stdout: exactly one JSON line: {"text": "..."} or {"error": "..."}
// Offline by construction: remote models are disabled, the model is read from
// <models_dir>/whisper-base (put there by the Rust downloader, SHA-256 verified).
import { pipeline, env } from "@huggingface/transformers";

const MODEL_ID = "whisper-base";

function readStdin() {
  return new Promise((resolve, reject) => {
    const chunks = [];
    process.stdin.on("data", (c) => chunks.push(c));
    process.stdin.on("end", () => resolve(Buffer.concat(chunks)));
    process.stdin.on("error", reject);
  });
}

function reply(obj) {
  process.stdout.write(JSON.stringify(obj) + "\n", () => process.exit(obj.error ? 1 : 0));
}

try {
  const modelsDir = process.argv[2];
  if (!modelsDir) throw new Error("falta el directorio de modelos");
  env.allowRemoteModels = false;
  env.allowLocalModels = true;
  env.useBrowserCache = false;
  env.localModelPath = modelsDir;

  const raw = await readStdin();
  if (raw.length === 0 || raw.length % 4 !== 0) throw new Error("audio inválido");
  const audio = new Float32Array(raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.length));

  const asr = await pipeline("automatic-speech-recognition", MODEL_ID, { dtype: "q8", device: "cpu" });
  const out = await asr(audio, { language: "es", task: "transcribe", chunk_length_s: 30 });
  const text = Array.isArray(out) ? out.map((o) => o.text).join(" ") : out.text;
  reply({ text: String(text ?? "").trim() });
} catch (e) {
  reply({ error: String(e && e.message ? e.message : e) });
}
