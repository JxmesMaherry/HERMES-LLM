import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const release = "0.20.0";
const archive = "0962c515acd9fb6937a658e9d8505200f72a6a0c6a2d334c0290b8002377dfb7";
const executable = "9263cc41641f056b32a09ac133974bed8359d3310d2f42f9e9e46b19760d80bf";
const directory = fileURLToPath(new URL("../apps/desktop/src-tauri/binaries/", import.meta.url));
const target = directory + "restic-aarch64-apple-darwin";
const digest = (bytes) => createHash("sha256").update(bytes).digest("hex");

if (existsSync(target) && digest(readFileSync(target)) === executable) {
  chmodSync(target, 0o755);
} else {
  mkdirSync(directory, { recursive: true });
  const temporary = target + ".download-" + process.pid;
  try {
    const compressed = execFileSync("/usr/bin/curl", [
      "--fail", "--silent", "--show-error", "--location", "--max-time", "120",
      `https://github.com/restic/restic/releases/download/v${release}/restic_${release}_darwin_arm64.bz2`,
    ], { maxBuffer: 32 * 1024 * 1024 });
    if (digest(compressed) !== archive) throw new Error("Restic download checksum mismatch");
    const binary = execFileSync("/usr/bin/bzip2", ["-dc"], {
      input: compressed,
      maxBuffer: 64 * 1024 * 1024,
    });
    if (digest(binary) !== executable) throw new Error("Restic executable checksum mismatch");
    writeFileSync(temporary, binary, { flag: "wx", mode: 0o755 });
    renameSync(temporary, target);
  } finally {
    rmSync(temporary, { force: true });
  }
}
console.log(`Verified Restic ${release} for Apple Silicon`);
