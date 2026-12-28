//! The engines and models Scanner Map offers. Every version is pinned and every
//! download has its published size and SHA-256, so nothing unexpected is ever run.

use crate::EngineKind::{self, Ai, Speech};
use crate::Hardware;
use serde::{Deserialize, Serialize};

pub(crate) const WHISPER_VERSION: &str = "b5907";
pub(crate) const LLAMA_VERSION: &str = "b13713";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub models: Vec<Model>,
    pub builds: Vec<Build>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRef {
    pub name: String,
    pub url: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub kind: EngineKind,
    pub id: String,
    pub name: String,
    pub about: String,
    pub size_bytes: u64,
    /// Memory in use while running, graphics memory on a graphics card.
    pub memory_mb: u64,
    /// The first is the one to load.
    pub files: Vec<FileRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Build {
    /// Folder name, unique per version.
    pub id: String,
    pub kind: EngineKind,
    pub version: String,
    pub os: String,
    pub arch: String,
    /// "cuda" | "vulkan" | "metal" | "cpu"
    pub accel: String,
    /// Oldest NVIDIA driver it works with; 0 for none.
    pub min_driver: u32,
    /// Oldest NVIDIA generation it has code for; 0 for any.
    pub min_compute: f32,
    pub size_bytes: u64,
    pub files: Vec<FileRef>,
}

impl Build {
    pub(crate) fn fits(&self, hw: &Hardware) -> bool {
        if self.os != hw.os || self.arch != hw.arch {
            return false;
        }
        match self.accel.as_str() {
            "cuda" => hw.nvidia().is_some_and(|g| {
                let driver = g.driver.split('.').next().and_then(|d| d.parse::<u32>().ok()).unwrap_or(u32::MAX);
                driver >= self.min_driver && (g.compute == 0.0 || g.compute >= self.min_compute)
            }),
            "vulkan" => hw.gpus.iter().any(|g| g.vram_mb >= 2048),
            _ => true,
        }
    }
}

type Files = &'static [(&'static str, u64, &'static str)];

/// kind, os, arch, accel, oldest driver, oldest generation, files. Best first.
#[rustfmt::skip]
const BUILDS: &[(EngineKind, &str, &str, &str, u32, f32, Files)] = &[
    (Speech, "windows", "x86_64", "cuda", 551, 0.0, &[("whisper-bin-win-cuda-12.4.0-x64.zip", 735571214, "34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039")]),
    (Speech, "windows", "x86_64", "cuda", 452, 0.0, &[("whisper-bin-win-cuda-11.8.0-x64.zip", 766166703, "0ac127220f4f2f97b93a183327a67d177cdbd8c755f0d5c91b56fda7196eff77")]),
    (Speech, "windows", "x86_64", "cpu", 0, 0.0, &[("whisper-bin-x64.zip", 9168428, "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b")]),
    (Speech, "windows", "aarch64", "cpu", 0, 0.0, &[("whisper-bin-win-cpu-arm64.zip", 4379517, "4e522946827dcbc517d3cd7ee8d6cfe760e8143076924ac8513622694aa3ccfd")]),
    (Speech, "linux", "x86_64", "cpu", 0, 0.0, &[("whisper-bin-ubuntu-x64.tar.gz", 10413708, "a6199027fe5b4239c84171d2bca4c0ff44ec86a515494d5a39b237b212d429bd")]),
    (Speech, "linux", "aarch64", "cpu", 0, 0.0, &[("whisper-bin-ubuntu-arm64.tar.gz", 4623550, "da2e86ac058e1db0281167355428665b82c0d92e4506d186a3894bec55ceefef")]),
    (Ai, "windows", "x86_64", "cuda", 580, 7.5, &[("llama-b13713-bin-win-cuda-13.5-x64.zip", 229816828, "745073a5c3c9154cbde17673eb99de03d4b0320df3c3311ebf6948b2b27b16ba"), ("cudart-llama-bin-win-cuda-13.5-x64.zip", 426314199, "c2bf4cc202bfbaaa7a0b75f5082457c3811326947bb216059b72839d844e9cba")]),
    (Ai, "windows", "x86_64", "cuda", 551, 0.0, &[("llama-b13713-bin-win-cuda-12.4-x64.zip", 392403319, "82e523fea7354b54eb73ed43a611f8bb1de17ba9dd534eabf075e7cb3a999ddd"), ("cudart-llama-bin-win-cuda-12.4-x64.zip", 391443627, "8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6")]),
    (Ai, "windows", "x86_64", "vulkan", 0, 0.0, &[("llama-b13713-bin-win-vulkan-x64.zip", 31191856, "4422c16104b21997deb6634bca93f42f08743b7552648d553f6f062835124dbe")]),
    (Ai, "windows", "x86_64", "cpu", 0, 0.0, &[("llama-b13713-bin-win-cpu-x64.zip", 27791429, "83abacdeba5de33b775e38d7febc88fc050ade1c86f23eebb5f476f1f3b1cdb5")]),
    (Ai, "windows", "aarch64", "vulkan", 0, 0.0, &[("llama-b13713-bin-win-vulkan-arm64.zip", 20360079, "04ed7fb6b70ec040b8e9b7507a4baff85d107dccecb23c854bfab9e3e56f15f4")]),
    (Ai, "windows", "aarch64", "cpu", 0, 0.0, &[("llama-b13713-bin-win-cpu-arm64.zip", 15610793, "5747dd1fdbd6ba26baf8503656023047c9aac6724ef9927d8a1b8ea96af9a879")]),
    (Ai, "linux", "x86_64", "cuda", 580, 7.5, &[("llama-b13713-bin-ubuntu-cuda-13.5-x64.tar.gz", 227638584, "bbb0da9bf19aa54b7db562d93e5424c1be11ac1e85c14c7c4898e4ce35d74c7b"), ("cudart-llama-b13713-bin-ubuntu-cuda-13.5-x64.tar.gz", 444080022, "64a7a630b1906201924dfcdb970eea384fab8791105b9d8f78d2d75256a2b198")]),
    (Ai, "linux", "x86_64", "cuda", 570, 0.0, &[("llama-b13713-bin-ubuntu-cuda-12.8-x64.tar.gz", 244413483, "5993197f497e3e9d9ad878c87122f26076702385a8a057ae8c6ca8647018a285"), ("cudart-llama-b13713-bin-ubuntu-cuda-12.8-x64.tar.gz", 594379777, "b71332c237b55e3993bf1dab460db14f578b638fdfdc81f4b70162d5a09c91bd")]),
    (Ai, "linux", "x86_64", "vulkan", 0, 0.0, &[("llama-b13713-bin-ubuntu-vulkan-x64.tar.gz", 29526695, "6568423ebafc6a455ff6cf168b99aacd955f56afccb071f61bcee36f3a3ee082")]),
    (Ai, "linux", "x86_64", "cpu", 0, 0.0, &[("llama-b13713-bin-ubuntu-x64.tar.gz", 24832079, "03c8435cd8469164c1feb99c62566ee771592f4f534a9fc809d33f0585af5fe9")]),
    (Ai, "linux", "aarch64", "cuda", 580, 7.5, &[("llama-b13713-bin-ubuntu-cuda-13.5-arm64.tar.gz", 222867547, "a871edf3e4e598e572a78da98d5a23428d7e1d55bbc6f5374ef209d217da883e"), ("cudart-llama-b13713-bin-ubuntu-cuda-13.5-arm64.tar.gz", 559873937, "4cc0e9524d13941b3f729bbed1771a25fa7fdc014767635aae6c8d4ad465c87d")]),
    (Ai, "linux", "aarch64", "vulkan", 0, 0.0, &[("llama-b13713-bin-ubuntu-vulkan-arm64.tar.gz", 24954858, "e3bba7444088d615ec24cec73ed20a1bb3b53be1ab24af7f6daab1f1433e0043")]),
    (Ai, "linux", "aarch64", "cpu", 0, 0.0, &[("llama-b13713-bin-ubuntu-arm64.tar.gz", 20266109, "641fad051c68d26148bba8ad558b7f9c5272db50adb188009067a476fa2580ec")]),
    (Ai, "macos", "aarch64", "metal", 0, 0.0, &[("llama-b13713-bin-macos-arm64.tar.gz", 17924285, "aa03e74b5edf1056511735e59e3949223cb1dcffe56fccda3e187f42f326c927")]),
];

/// kind, id, name, about, memory in MB, files. Smallest first.
#[rustfmt::skip]
const MODELS: &[(EngineKind, &str, &str, &str, u64, Files)] = &[
    (Speech, "tiny.en-q5", "Whisper Tiny", "Very fast, makes many mistakes on radio. For very small computers.", 200, &[("ggerganov/whisper.cpp/resolve/main/ggml-tiny.en-q5_1.bin", 32166155, "c77c5766f1cef09b6b7d47f21b546cbddd4157886b3b5d6d4f709e91e66c7c2b")]),
    (Speech, "base.en-q5", "Whisper Base (small file)", "Fast, fair accuracy.", 300, &[("ggerganov/whisper.cpp/resolve/main/ggml-base.en-q5_1.bin", 59721011, "4baf70dd0d7c4247ba2b81fafd9c01005ac77c2f9ef064e00dcf195d0e2fdd2f")]),
    (Speech, "base.en", "Whisper Base", "Fast, fair accuracy. Good on an older computer without a graphics card.", 400, &[("ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin", 147964211, "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002")]),
    (Speech, "small.en-q5", "Whisper Small (small file)", "Good accuracy on a modern processor.", 500, &[("ggerganov/whisper.cpp/resolve/main/ggml-small.en-q5_1.bin", 190098681, "bfdff4894dcb76bbf647d56263ea2a96645423f1669176f4844a1bf8e478ad30")]),
    (Speech, "small.en", "Whisper Small", "Good accuracy on a modern processor or a small graphics card.", 900, &[("ggerganov/whisper.cpp/resolve/main/ggml-small.en.bin", 487614201, "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d")]),
    (Speech, "medium.en-q5", "Whisper Medium", "Better than Small, slower than Turbo on a graphics card.", 1100, &[("ggerganov/whisper.cpp/resolve/main/ggml-medium.en-q5_0.bin", 539225533, "76733e26ad8fe1c7a5bf7531a9d41917b2adc0f20f2e4f5531688a8c6cd88eb0")]),
    (Speech, "large-v3-turbo-q5", "Whisper Turbo (small file)", "Close to the best accuracy in little graphics memory.", 1200, &[("ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin", 574041195, "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2")]),
    (Speech, "large-v3-turbo", "Whisper Turbo", "The best balance of accuracy and speed on a graphics card.", 2450, &[("ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin", 1624555275, "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69")]),
    (Speech, "large-v3-q5", "Whisper Large (small file)", "Highest accuracy, several times slower than Turbo.", 1900, &[("ggerganov/whisper.cpp/resolve/main/ggml-large-v3-q5_0.bin", 1081140203, "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1")]),
    (Speech, "large-v3", "Whisper Large", "Highest accuracy, several times slower than Turbo.", 4000, &[("ggerganov/whisper.cpp/resolve/main/ggml-large-v3.bin", 3095033483, "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2")]),
    (Ai, "qwen3.5-2b", "Qwen 3.5 2B", "Basic: tidies details, misses the harder ones.", 2200, &[("unsloth/Qwen3.5-2B-GGUF/resolve/main/Qwen3.5-2B-Q4_K_M.gguf", 1280835840, "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223")]),
    (Ai, "qwen3.5-4b", "Qwen 3.5 4B", "Good for its size. Fits an 8 GB card beside speech.", 3900, &[("unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf", 2740937888, "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4")]),
    (Ai, "qwen3.5-9b", "Qwen 3.5 9B", "Reliable extraction. Fits a 10 GB card beside speech.", 6700, &[("unsloth/Qwen3.5-9B-GGUF/resolve/main/Qwen3.5-9B-Q4_K_M.gguf", 5680522464, "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8")]),
    (Ai, "gemma-4-12b", "Gemma 4 12B", "Strong understanding. Fits a 12 GB card beside speech.", 7900, &[("unsloth/gemma-4-12B-it-qat-GGUF/resolve/main/gemma-4-12B-it-qat-UD-Q4_K_XL.gguf", 6716356800, "90fd44e29e0d7cffeb0fd00dc73cfdab9ed0b0e95306ecf7821ea634c940c370")]),
    (Ai, "gemma-4-26b", "Gemma 4 26B", "Fast and strong. Fits a 20 GB card beside speech.", 15600, &[("unsloth/gemma-4-26B-A4B-it-qat-GGUF/resolve/main/gemma-4-26B-A4B-it-qat-UD-Q4_K_XL.gguf", 14249047104, "a7c5bc715f5ff8e99a3e8901ce7d2b42b402c669bf24f7c5250747633d0f5891")]),
    (Ai, "qwen3.5-35b-compact", "Qwen 3.5 35B (compact)", "Fast and very capable. Fits a 24 GB card beside speech.", 18700, &[("unsloth/Qwen3.5-35B-A3B-GGUF/resolve/main/Qwen3.5-35B-A3B-UD-IQ4_XS.gguf", 17486174848, "745def087c9ec34d12a94eb9b31eb52dba958b36def510b7e8f6f2e6bf1be123")]),
    (Ai, "qwen3.5-35b", "Qwen 3.5 35B", "Fast and very capable. Fits a 32 GB card beside speech.", 23000, &[("unsloth/Qwen3.5-35B-A3B-GGUF/resolve/main/Qwen3.5-35B-A3B-Q4_K_M.gguf", 22016023168, "3b46d1066bc91cc2d613e3bc22ce691dd77e6f0d33c9060690d24ce6de494375")]),
    (Ai, "qwen4-35b", "Qwen 4 35B", "The newest and most capable here. Fits a 32 GB card beside speech; a third of it stays on the disk, best an SSD.", 23800, &[("unsloth/Qwen4-35B-A3B-GGUF/resolve/main/UD-Q4_K_M/Qwen4-35B-A3B-UD-Q4_K_M-00001-of-00002.gguf", 23664328800, "d37d19099ff3c2eebc58c0bea9e0919fb4a1a4697d61e6081660762489b5f433"), ("unsloth/Qwen4-35B-A3B-GGUF/resolve/main/UD-Q4_K_M/Qwen4-35B-A3B-UD-Q4_K_M-00002-of-00002.gguf", 11520258240, "419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4")]),
];

/// Finds the parts with voice in them, so silence isn't "transcribed".
pub(crate) fn voice_detector() -> FileRef {
    file("https://huggingface.co/ggml-org/whisper-vad/resolve/main/", &("ggml-silero-v6.2.0.bin", 885_098, "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987"))
}

fn file(base: &str, (path, size_bytes, sha256): &(&str, u64, &str)) -> FileRef {
    FileRef { name: path.rsplit('/').next().unwrap_or(path).into(), url: format!("{base}{path}"), size_bytes: *size_bytes, sha256: (*sha256).into() }
}

pub fn catalog() -> Catalog {
    let models = MODELS.iter().map(|(kind, id, name, about, memory_mb, files)| {
        let files: Vec<FileRef> = files.iter().map(|f| file("https://huggingface.co/", f)).collect();
        Model { kind: *kind, id: (*id).into(), name: (*name).into(), about: (*about).into(), size_bytes: files.iter().map(|f| f.size_bytes).sum(), memory_mb: *memory_mb, files }
    }).collect();
    let builds = BUILDS.iter().map(|(kind, os, arch, accel, min_driver, min_compute, files)| {
        let (engine, version, repo) = match kind {
            Speech => ("whisper", WHISPER_VERSION, "whisper.cpp"),
            Ai => ("llama", LLAMA_VERSION, "llama.cpp"),
        };
        let base = format!("https://github.com/ggml-org/{repo}/releases/download/{version}/");
        let files: Vec<FileRef> = files.iter().map(|f| file(&base, f)).collect();
        // Two CUDA builds of one version differ by the oldest driver they take.
        let id = if *accel == "cuda" { format!("{engine}-{version}-cuda{min_driver}") } else { format!("{engine}-{version}-{accel}") };
        Build {
            id, kind: *kind, version: version.into(), os: (*os).into(), arch: (*arch).into(), accel: (*accel).into(),
            min_driver: *min_driver, min_compute: *min_compute, size_bytes: files.iter().map(|f| f.size_bytes).sum(), files,
        }
    }).collect();
    Catalog { models, builds }
}

impl Catalog {
    pub fn model(&self, kind: EngineKind, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.kind == kind && m.id == id)
    }

    /// Builds to try in order: the asked-for kind first, then what still works.
    pub(crate) fn builds_for(&self, kind: EngineKind, accel: &str, hw: &Hardware) -> Vec<Build> {
        let fitting = || self.builds.iter().filter(|b| b.kind == kind && b.fits(hw));
        let order: &[&str] = match accel {
            "cpu" => &["cpu", "metal"],
            "vulkan" => &["vulkan", "cpu"],
            _ => &["metal", "cuda", "vulkan", "cpu"],
        };
        order.iter().flat_map(|a| fitting().filter(move |b| b.accel == *a)).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Gpu;
    use std::collections::HashSet;

    #[test]
    fn every_download_is_pinned() {
        let c = catalog();
        for f in c.models.iter().flat_map(|m| &m.files).chain(c.builds.iter().flat_map(|b| &b.files)).chain([&voice_detector()]) {
            assert!(f.sha256.len() == 64 && f.sha256.bytes().all(|b| b.is_ascii_hexdigit()) && f.size_bytes > 100_000 && f.url.starts_with("https://"), "{f:?}");
        }
        assert_eq!(c.models.iter().map(|m| &m.id).collect::<HashSet<_>>().len(), c.models.len());
        assert_eq!(c.builds.iter().map(|b| (&b.id, &b.os, &b.arch)).collect::<HashSet<_>>().len(), c.builds.len());
        // Qwen 4 leaves its second file, a big lookup table, on the disk and reads from it as needed.
        assert!(c.models.iter().all(|m| m.memory_mb * 1_048_576 > if m.id == "qwen4-35b" { m.files[0].size_bytes } else { m.size_bytes }));
    }

    #[test]
    fn falls_back_from_cuda_to_cpu() {
        let gpu = |driver: &str, compute| Hardware { os: "windows".into(), arch: "x86_64".into(), gpus: vec![Gpu { vendor: "nvidia".into(), vram_mb: 8000, driver: driver.into(), compute, ..Gpu::default() }], ..Hardware::default() };
        let ids = |kind, accel: &str, hw: &Hardware| catalog().builds_for(kind, accel, hw).into_iter().map(|b| b.id.split('-').nth(2).unwrap_or_default().to_string()).collect::<Vec<_>>();
        assert_eq!(ids(Ai, "auto", &gpu("621.40", 12.0)), ["cuda580", "cuda551", "vulkan", "cpu"]);
        assert_eq!(ids(Ai, "auto", &gpu("581.0", 6.1)), ["cuda551", "vulkan", "cpu"], "older cards need the older build");
        assert_eq!(ids(Speech, "cuda", &gpu("470.0", 6.1)), ["cuda452", "cpu"]);
        assert_eq!(ids(Speech, "cpu", &gpu("621.40", 12.0)), ["cpu"]);
        assert_eq!(ids(Speech, "auto", &Hardware { os: "macos".into(), arch: "aarch64".into(), ..Hardware::default() }).len(), 0);
    }
}
