use crate::error::{message, Result};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn app_data(home: &Path) -> PathBuf {
    home.join("Library/Application Support/com.jxmesmaherry.hermesllm")
}

pub(crate) struct LaunchAgent {
    domain: String,
    label: &'static str,
    pub path: PathBuf,
}

impl LaunchAgent {
    pub fn new(home: &Path, label: &'static str) -> Result<Self> {
        let result = Command::new("/usr/bin/id").arg("-u").output()?;
        let uid = std::str::from_utf8(&result.stdout)
            .unwrap_or_default()
            .trim();
        if !result.status.success() || uid.parse::<u32>().ok().filter(|id| *id > 0).is_none() {
            return Err(message(
                "Run Anamnesis setup as the logged-in Mac user, without sudo.",
            ));
        }
        Ok(Self {
            domain: format!("gui/{uid}"),
            label,
            path: home
                .join("Library/LaunchAgents")
                .join(format!("{label}.plist")),
        })
    }

    pub fn stop(&self) -> Result<()> {
        let service = format!("{}/{}", self.domain, self.label);
        if self.loaded()?
            && !Command::new("/bin/launchctl")
                .args(["bootout", &service])
                .status()?
                .success()
        {
            return Err(message("Could not stop the Anamnesis background service."));
        }
        Ok(())
    }

    pub fn loaded(&self) -> Result<bool> {
        let service = format!("{}/{}", self.domain, self.label);
        Ok(Command::new("/bin/launchctl")
            .args(["print", &service])
            .output()?
            .status
            .success())
    }

    // A loaded job from a previous installation may point to an app that has moved.
    pub fn current(&self, expected: &[u8]) -> Result<bool> {
        if !std::fs::read(&self.path).is_ok_and(|bytes| bytes == expected) {
            return Ok(false);
        }
        self.loaded()
    }

    pub fn start(&self) -> Result<()> {
        if !Command::new("/bin/launchctl")
            .args(["bootstrap", &self.domain])
            .arg(&self.path)
            .status()?
            .success()
        {
            return Err(message("Could not load the Anamnesis background service. Run setup from the logged-in Mac desktop."));
        }
        Ok(())
    }
}
