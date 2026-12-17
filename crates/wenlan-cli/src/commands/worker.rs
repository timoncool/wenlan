use super::{busy, ensure, fs, Context, Duration, PathBuf, Result};
use std::path::Path;
use std::process::{Child, Command, Stdio};
#[derive(serde::Deserialize)]
pub(super) struct Config {
    pub home: PathBuf,
    pub exe: PathBuf,
    pub model: PathBuf,
    pub lora: PathBuf,
    pub draft: PathBuf,
}
fn hidden(p: &Path) -> Command {
    let mut cmd = Command::new(p);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.stdin(Stdio::null());
    cmd
}
#[cfg(windows)]
#[path = "local_gpu.rs"]
mod local_gpu;
#[cfg(windows)]
use local_gpu::control;
#[cfg(not(windows))]
fn control(_: &Path, _: &str, _: u32) -> Result<()> {
    anyhow::bail!("managed Seppia requires Windows")
}
pub(super) struct Worker {
    cfg: Config,
    child: Option<Child>,
    restore: bool,
    _lock: fs::File,
}
impl Worker {
    pub fn acquire(path: &Path) -> Result<Self> {
        let cfg: Config =
            serde_json::from_str(fs::read_to_string(path)?.trim_start_matches('\u{feff}'))?;
        for f in [&cfg.exe, &cfg.model, &cfg.lora, &cfg.draft] {
            ensure!(f.is_absolute() && f.exists(), "missing {}", f.display())
        }
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(cfg.home.join("wiki-gpu.lock"))?;
        fs2::FileExt::try_lock_exclusive(&lock).context("synthesis already running")?;
        Ok(Self {
            cfg,
            child: None,
            restore: false,
            _lock: lock,
        })
    }
    pub async fn start(&mut self, c: &reqwest::Client) -> Result<()> {
        if let Some(ch) = &mut self.child {
            ensure!(ch.try_wait()?.is_none(), "Seppia exited");
            return Ok(());
        }
        let x = &self.cfg;
        ensure!(!busy(8181), "Seppia port occupied");
        control(&x.home, "Check", 0)?;
        self.restore = true;
        control(&x.home, "Pause", 0)?;
        ensure!(!busy(18547) && !busy(8181), "GPU occupied");
        let log = fs::File::create(x.home.join("logs/wiki-worker.log"))?;
        let ch = hidden(&x.exe)
            .arg("serve")
            .arg(&x.model)
            .arg("--lora")
            .arg(format!("{}:0.55", x.lora.display()))
            .args(["--drafter", "hybrid", "--drafter-path"])
            .arg(&x.draft)
            .args([
                "--quant",
                "kv=fp8",
                "--embed-host",
                "--ctx",
                "262144",
                "--vision",
                "off",
                "--temperature",
                "1.0",
                "--top-p",
                "0.95",
                "--top-k",
                "20",
                "--port",
                "8181",
            ])
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        self.child = Some(ch);
        let child = self.child.as_mut().unwrap();
        for _ in 0..300 {
            ensure!(
                child.try_wait()?.is_none(),
                "Seppia exited during startup; see wiki-worker.log"
            );
            if c.get("http://127.0.0.1:8181/v1/models")
                .timeout(Duration::from_secs(2))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                if let Err(e) = control(&x.home, "Verify", child.id()) {
                    self.finish()?;
                    return Err(e);
                }
                eprintln!("Seppia IQ4 ready pid={}", child.id());
                return Ok(());
            }
            tokio::time::sleep(Duration::from_secs(1)).await
        }
        self.finish()?;
        anyhow::bail!("Seppia startup timeout")
    }
    pub fn finish(&mut self) -> Result<()> {
        if let Some(ch) = &mut self.child {
            if ch.try_wait()?.is_none() {
                ch.kill()?;
            }
            ch.wait()?;
            self.child = None;
        }
        if self.restore {
            control(&self.cfg.home, "Restore", 0)?;
            self.restore = false;
        }
        Ok(())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Err(e) = self.finish() {
            eprintln!("GPU recovery failed: {e:#}")
        }
    }
}
