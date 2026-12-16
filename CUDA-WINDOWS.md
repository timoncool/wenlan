# Wenlan CUDA server for Windows

Fork base: v0.23.4. This branch targets the Windows **server**. Use the commands below, not upstream desktop release workflows: those still stage CPU ONNX Runtime and Vulkan.

- The original FastEmbed BGE model, tokenizer, pooling and dimensions are unchanged. The Windows initializer explicitly registers the ONNX Runtime CUDA provider on device 0 with TF32 and fails registration rather than silently switching the whole session to CPU. Some shape operations can still run on CPU.
- Windows llama.cpp is built with CUDA instead of Vulkan. This is independent of the embedding provider.
- Background recovery distributes similar lengths across independent sessions, then restores input order before the original guarded write transaction. The indexed cursor lower bound avoids scanning past previously processed IDs. Existing non-null embeddings are not recomputed.
- More lanes mean more VRAM. The default is one; an absolute HF_HOME pointing at the shared model cache is required for multiple lanes. Set WENLAN_CUDA_LANES (1–10) and WENLAN_CUDA_BATCH (1–128; default 32) before starting the server.

## Build

Use a VS x64 Developer PowerShell with Rust, Windows SDK, libclang, CMake, Ninja and the CUDA Toolkit. Tested build settings: VS 2026, CUDA 13.5 and RTX 4090. Change CUDAARCHS for a different target. The forced include exposes CCCL's strided iterator to the pinned llama.cpp.

~~~powershell
$env:CUDAARCHS = '89'
$env:CMAKE_GENERATOR = 'Ninja'
$env:CUDACXX = (Get-Command nvcc.exe).Source
$env:NVCC_PREPEND_FLAGS = '--pre-include cuda/iterator'
$env:CARGO_PROFILE_RELEASE_LTO = 'false'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '64'
$env:CARGO_PROFILE_RELEASE_OPT_LEVEL = '1'
$env:CARGO_PROFILE_RELEASE_DEBUG = '0'
cargo build --locked --release -p wenlan-server --bin wenlan-server -j 12
~~~

## Runtime

Use a separate directory for the new executable. Stage a matching GPU build of onnxruntime.dll, onnxruntime_providers_shared.dll and onnxruntime_providers_cuda.dll beside it. The release CPU DLL alone is insufficient. Put matching CUDA, cuBLAS and cuDNN runtime directories on PATH. Python is not required to run this server.

Back up the database while the original server is stopped. Test on a separate data root and loopback port first. Never start two writers on the same root.

~~~powershell
$env:ORT_DYLIB_PATH = (Resolve-Path .\onnxruntime.dll).Path
$env:HF_HOME = (Resolve-Path .\models).Path
$env:WENLAN_CUDA_BATCH = '8'
$env:WENLAN_CUDA_LANES = '2'
$env:WENLAN_DATA_DIR = (Resolve-Path .\library).Path
.\wenlan-server.exe --data-dir $env:WENLAN_DATA_DIR --bind-addr 127.0.0.1:7878
~~~

Check /api/status for embedding_model readiness and verify that the server loads onnxruntime_providers_cuda.dll. The separate on_device_inference status describes llama.cpp, not FastEmbed. Measure actual committed rows, not only inference speed.
