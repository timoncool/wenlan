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

## Optional Giga profile (Windows CUDA server)

Use a **new data root** with a consistent offline snapshot, not the live database. The original default FastEmbed path is not used in this profile. The Giga profile removes the derived memories DiskANN index and clears incompatible memory embeddings on first initialization. Keep the original backup. Do not open the dedicated database in an upstream client that writes directly to SQLite. Use the server API. Do not reuse the profile for another quant or model. The app does not convert pre-existing vector collections outside memories.

1. Build the server as above. From a VS developer shell at the repo root build the matching CUDA extension with CUDA 13.5 and the SQLite headers from libsql-ffi 0.10.0:

~~~powershell
$inc=(Get-Item "$HOME/.cargo/registry/src/*/libsql-ffi-0.10.0/bundled/src").FullName
nvcc -DWENLAN_DIM=1024 -O3 -arch=sm_89 -std=c++20 --shared '-Xcompiler=/EHsc,/Zc:preprocessor' -I $inc crates/wenlan-core/src/wenlan_flat.cu -lcublas -o wenlan_giga.dll
$env:WENLAN_DIM='1024'
$env:WENLAN_TILED='1'
python scripts/flat_test.py ./wenlan_giga.dll
~~~

Copy wenlan_giga.dll alongside the server executable. Python/NumPy are needed for the synthetic test only. The default 768d flat build uses a separate DLL (omit -DWENLAN_DIM and name it wenlan_flat.dll).

2. Use a local, bidirectional Giga-Embeddings-instruct-480M-0826 GGUF with mean pooling. Verify the SHA-256 of the file. Set WENLAN_GIGA to that lowercase hex digest, and put the same digest as plain ASCII in memorydb/giga-480m-v1 in the **new root only**, once. Use a random per-install API key in a private file, and set WENLAN_GIGA_TOKEN to its contents without a trailing newline. Launch one persistent llama-server on loopback, using the same digest as its model alias. The alias is checked on each response; the launcher is responsible for verifying the model bytes.

~~~powershell
llama-server -m $model --alias $env:WENLAN_GIGA --api-key-file $keyfile --host 127.0.0.1 --port 18547 --embedding --no-webui -kvu -cb --pooling mean -ngl 99 -ot '^token_embd[.]weight$=CUDA0' -fa on -c 32768 -b 8192 -ub 8192 -np 32 -t 8 --no-warmup
~~~

3. On a staged snapshot with the four empty 768d auxiliary tables, run the following once while offline, from the repo root using the same Rust toolchain and release artifacts. The utility refuses populated auxiliary tables, preserves triggers and tests the vector indexes before committing. Point $deps at the actual Cargo release/deps directory.

~~~powershell
$deps = "target/release/deps"
$ls = (Get-Item "$deps/liblibsql-*.rlib").FullName
$tok = (Get-Item "$deps/libtokio-*.rlib").FullName
rustc --edition 2021 -C panic=abort -L "dependency=$deps" --extern "libsql=$ls" --extern "tokio=$tok" scripts/giga_aux.rs -o giga_aux.exe
.\giga_aux.exe "$env:WENLAN_DATA_DIR\memorydb"
~~~

4. In the Wenlan process set WENLAN_FLAT=1, WENLAN_TILED=1, WENLAN_CUDA_BATCH=32, WENLAN_CUDA_LANES=1, WENLAN_GIGA and WENLAN_GIGA_TOKEN as above. Optional WENLAN_DB_CACHE_MIB tunes the SQLite cache. WENLAN_PROFILE_BACKFILL=1 logs read, inference and transaction timings. Check /api/health and /api/status. Stop Wenlan before stopping the local model server.

The local encoder returns 1024 floats for both documents and instructed queries. Vectors are L2 normalized. Global memories KNN uses a resident GPU matrix, cuBLAS SGEMV and CUB top-k; tiled selection reduces candidates before final selection. Only the retrieved scores are sorted on host. Equal scores at the cutoff can yield different tied IDs. SQLite triggers journal changes for lazy refresh. First search loads the matrix; filtered SQL, FTS, text preparation, and database commits still use CPU. This is not a replacement for every vector operation in the application.
