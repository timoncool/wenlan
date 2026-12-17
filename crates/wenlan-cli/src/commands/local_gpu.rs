//! Windows handoff for the managed local Steep worker. Only the already
//! verified loopback Giga instance for the same library can be released.
use super::*;
use anyhow::bail;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::thread::sleep;
use sysinfo::{Pid, ProcessesToUpdate, System};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
const API: &str = "http://127.0.0.1:7878/api";
fn owner(port: u16) -> Result<Option<u32>> {
    let mut size = 0u32;
    for _ in 0..5 {
        let mut buf = vec![0u32; (size as usize).div_ceil(4).max(1)];
        size = (buf.len() * 4) as u32;
        // SAFETY: DWORD-aligned buffer of size bytes. Only initialized
        // rows bounded by the allocation are read after ERROR_SUCCESS.
        let status = unsafe {
            GetExtendedTcpTable(
                buf.as_mut_ptr().cast(),
                &mut size,
                0,
                2,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if status == 122 {
            continue;
        }
        ensure!(status == 0, "TCP lookup: {status}");
        let n = buf[0] as usize;
        ensure!(
            n <= ((buf.len() - 1) * 4) / std::mem::size_of::<MIB_TCPROW_OWNER_PID>(),
            "bad listener table"
        );
        let mut found = None;
        for i in 0..n {
            let row = unsafe {
                buf.as_ptr()
                    .add(1)
                    .cast::<MIB_TCPROW_OWNER_PID>()
                    .add(i)
                    .read_unaligned()
            };
            if u16::from_be(row.dwLocalPort as u16) == port {
                ensure!(
                    row.dwLocalAddr.to_ne_bytes() == [127, 0, 0, 1] && found.is_none(),
                    "unexpected listener {port}"
                );
                found = Some(row.dwOwningPid);
            }
        }
        return Ok(found);
    }
    bail!("unstable listener table")
}
fn proc_info(pid: u32) -> Result<System> {
    let mut s = System::new();
    s.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[Pid::from_u32(pid)]),
        true,
        sysinfo::ProcessRefreshKind::nothing()
            .with_exe(sysinfo::UpdateKind::Always)
            .with_cmd(sysinfo::UpdateKind::Always),
    );
    ensure!(
        s.process(Pid::from_u32(pid)).is_some(),
        "process disappeared"
    );
    Ok(s)
}
fn server(home: &Path) -> PathBuf {
    home.join("cuda/giga/wenlan-server.exe")
}
fn llama() -> Result<PathBuf> {
    Ok(PathBuf::from(std::env::var_os("USERPROFILE").context("user profile")?).join(".lmstudio/extensions/backends/llama.cpp-win-x86_64-nvidia-cuda13-avx2-2.86.0/llama-server.exe"))
}
async fn phase(home: &Path, op: &str, pid: u32) -> Result<()> {
    let c = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(90))
        .build()?;
    let data = home.join("studios-giga");
    let secret = data.join("giga.key");
    let auth = fs::read_to_string(&secret)?;
    let cfg: Value = serde_json::from_slice(&fs::read(home.join("cuda/giga.json"))?)?;
    let sha = cfg["sha"].as_str().context("Giga sha")?;
    let model = home
        .join("models/compare/giga-test")
        .join(cfg["name"].as_str().context("weights")?);
    if op == "Verify" {
        ensure!(
            owner(8181)? == Some(pid) && owner(18547)?.is_none(),
            "wrong worker"
        );
        return Ok(());
    }
    ensure!(owner(8181)?.is_none(), "Seppia still active");
    if op != "Restore" {
        let sid = owner(7878)?.context("Wenlan not running")?;
        let lid = owner(18547)?.context("Giga not running")?;
        let ss = proc_info(sid)?;
        let ls = proc_info(lid)?;
        let sp = ss.process(Pid::from_u32(sid)).unwrap();
        let lp = ls.process(Pid::from_u32(lid)).unwrap();
        ensure!(
            sp.exe() == Some(server(home).as_path()) && lp.exe() == Some(llama()?.as_path()),
            "unexpected workers"
        );
        for f in [&secret, &model] {
            ensure!(
                lp.cmd().iter().any(|s| Path::new(s) == f),
                "different library or Giga model"
            )
        }
        let health: Value = c
            .get(format!("{API}/health"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        ensure!(
            health["data_root"].as_str().map(Path::new) == Some(data.as_path()),
            "wrong data root"
        );
        let status: Value = c
            .get(format!("{API}/status"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        ensure!(status["queue"]["state"] == "idle", "import busy");
        if op == "Check" {
            return Ok(());
        }
        ensure!(
            op == "Pause" && owner(7878)? == Some(sid) && owner(18547)? == Some(lid),
            "worker changed"
        );
        c.post(format!("{API}/shutdown"))
            .header(
                "x-wenlan-expected-root",
                health["data_root_identity"].as_str().context("identity")?,
            )
            .send()
            .await?
            .error_for_status()?;
        for _ in 0..1200 {
            if owner(7878)?.is_none() && proc_info(sid).is_err() {
                break;
            }
            sleep(Duration::from_millis(100))
        }
        ensure!(
            owner(7878)?.is_none() && proc_info(sid).is_err(),
            "daemon busy"
        );
        if owner(18547)? == Some(lid) {
            ensure!(lp.kill(), "Giga shutdown failed")
        }
        for _ in 0..300 {
            if owner(18547)?.is_none() && proc_info(lid).is_err() {
                return Ok(());
            }
            sleep(Duration::from_millis(100))
        }
        bail!("Giga did not exit")
    }
    if owner(7878)?.is_some() {
        bail!("server already running at restore")
    }
    ensure!(
        fs::read_to_string(data.join("memorydb/giga-480m-v1"))?.trim() == sha,
        "model fingerprint changed"
    );
    if owner(18547)?.is_none() {
        let mut h = Sha256::new();
        std::io::copy(&mut fs::File::open(&model)?, &mut h)?;
        ensure!(format!("{:x}", h.finalize()) == sha, "wrong weights");
        let exe = llama()?;
        let log = fs::File::create(home.join("logs/giga-managed.log"))?;
        let mut ch = hidden(&exe)
            .current_dir(exe.parent().unwrap())
            .arg("-m")
            .arg(&model)
            .args(["--alias", sha, "--api-key-file"])
            .arg(&secret)
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                "18547",
                "--embedding",
                "--no-webui",
                "-kvu",
                "-cb",
                "--pooling",
                "mean",
                "-ngl",
                "99",
                "-ot",
                "^token_embd[.]weight$=CUDA0",
                "-fa",
                "on",
                "-c",
                "32768",
                "-b",
                "8192",
                "-ub",
                "8192",
                "-np",
                "32",
                "-t",
                "8",
                "--no-warmup",
                "--log-verbosity",
                "2",
            ])
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        for _ in 0..300 {
            ensure!(ch.try_wait()?.is_none(), "Giga exited");
            if owner(18547)? == Some(ch.id()) {
                break;
            }
            sleep(Duration::from_millis(100))
        }
        ensure!(owner(18547)? == Some(ch.id()), "Giga failed to bind");
    } else {
        bail!("unexpected Giga on restore")
    }
    let mut ready = false;
    for _ in 0..80 {
        if let Ok(r) = c
            .post("http://127.0.0.1:18547/v1/embeddings")
            .bearer_auth(auth.trim())
            .json(&json!({"input":["test"],"encoding_format":"float"}))
            .send()
            .await
        {
            if r.status().is_success() {
                let v: Value = r.json().await?;
                ready = v["model"] == sha
                    && v["data"][0]["embedding"].as_array().map(Vec::len) == Some(1024);
                break;
            }
        }
        sleep(Duration::from_millis(400))
    }
    ensure!(ready, "Giga probe failed");
    let path = std::env::join_paths([home.join("cuda"), home.join("bin")].into_iter().chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
    ))?;
    let log = fs::File::create(home.join("logs/read-managed.log"))?;
    let mut ch = hidden(&server(home))
        .current_dir(home)
        .env("PATH", path)
        .env("HF_HOME", home.join("models"))
        .env("WENLAN_HOME", home.join("home"))
        .env("WENLAN_DATA_DIR", &data)
        .env("WENLAN_GIGA", sha)
        .env("WENLAN_COMPACT_SOURCE", "obsidian-studios")
        .env("WENLAN_GIGA_TOKEN", auth.trim())
        .env("WENLAN_FLAT", "1")
        .env("WENLAN_TILED", "1")
        .env("WENLAN_CUDA_LANES", cfg["lanes"].to_string())
        .env("WENLAN_CUDA_BATCH", cfg["batch"].to_string())
        .env("WENLAN_DB_CACHE_MIB", "4096")
        .env("WENLAN_PROFILE_BACKFILL", "1")
        .env("RAYON_NUM_THREADS", "8")
        .env("ORT_DYLIB_PATH", home.join("cuda/onnxruntime.dll"))
        .arg("--data-dir")
        .arg(&data)
        .args(["--bind-addr", "127.0.0.1:7878"])
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()?;
    for _ in 0..150 {
        ensure!(ch.try_wait()?.is_none(), "read daemon exited");
        if owner(7878)? == Some(ch.id()) {
            if let Ok(r) = c.get(format!("{API}/status")).send().await {
                if r.status().is_success()
                    && r.json::<Value>().await?["embedding_model"]["state"] == "ready"
                {
                    return Ok(());
                }
            }
        }
        sleep(Duration::from_millis(500))
    }
    bail!("Wenlan startup timeout")
}
pub(super) fn control(home: &Path, op: &str, pid: u32) -> Result<()> {
    std::thread::scope(|s| {
        s.spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(phase(home, op, pid))
        })
        .join()
        .map_err(|_| anyhow::anyhow!("GPU controller failed"))?
    })
}
