mod server;

use crate::{
    archive::Status,
    archive_chat::{selected_archive, validate_local_model},
    config::atomic_write,
    error::{message, Result},
};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

const LABEL: &str = "com.jxmesmaherry.hermesllm.remote";
const CONFIG_FILE: &str = "remote.json";
const HTTPS_PORT: u16 = 7443;
const LOOPBACK_PORT: u16 = 17741;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    hostname: String,
    owner: String,
    archive_id: Uuid,
    model: String,
    semantic: bool,
}

impl Settings {
    fn validate(&self) -> Result<()> {
        let valid_hostname = self.hostname.len() <= 253
            && self.hostname.strip_suffix(".ts.net").is_some_and(|prefix| {
                prefix.split('.').count() == 2
                    && prefix.split('.').all(|label| {
                        !label.is_empty()
                            && label.len() <= 63
                            && !label.starts_with('-')
                            && !label.ends_with('-')
                            && label.bytes().all(|byte| {
                                byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
                            })
                    })
            });
        if !valid_hostname {
            return Err(message(
                "Enter the Mac’s full Tailscale DNS name, without https:// or a port.",
            ));
        }
        if self.owner.is_empty()
            || self.owner.len() > 254
            || !self
                .owner
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && byte != b',')
        {
            return Err(message("Enter the exact account login shown in Tailscale."));
        }
        validate_local_model(&self.model)
    }

    fn authority(&self) -> String {
        format!("{}:{HTTPS_PORT}", self.hostname)
    }

    fn origin(&self) -> String {
        format!("https://{}", self.authority())
    }
}

pub fn run_cli() -> bool {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(mode @ ("--remote-enable" | "--remote-disable" | "--remote-serve")) =
        args.first().map(String::as_str)
    else {
        return false;
    };
    if let Err(error) = cli(mode, &args[1..]) {
        eprintln!("HERMES remote access: {error}");
        std::process::exit(1);
    }
    true
}

fn cli(mode: &str, args: &[String]) -> Result<()> {
    let home = env::home_dir().ok_or_else(|| message("Could not find your Mac home folder."))?;
    let root = home.join("Library/Application Support/com.jxmesmaherry.hermesllm");
    match (mode, args) {
        ("--remote-enable", [hostname, owner, model, options @ ..])
            if options.is_empty() || options == ["--semantic"] =>
        {
            enable(&home, &root, hostname, owner, model, !options.is_empty())
        }
        ("--remote-disable", []) => {
            let agent = LaunchAgent::new(&home)?;
            agent.stop()?;
            remove_if_present(&agent.path)?;
            remove_if_present(&root.join(CONFIG_FILE))?;
            println!("HERMES remote access is disabled.");
            Ok(())
        }
        ("--remote-serve", []) => {
            let mut config = Vec::new();
            fs::File::open(root.join(CONFIG_FILE))?
                .take(4097)
                .read_to_end(&mut config)?;
            if config.len() > 4096 {
                return Err(message("The remote access configuration is too large."));
            }
            let settings: Settings = serde_json::from_slice(&config)?;
            settings.validate()?;
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()?
                .block_on(server::serve(root, settings))
        }
        _ => Err(message(
            "Usage: --remote-enable HOSTNAME OWNER MODEL [--semantic] or --remote-disable",
        )),
    }
}

fn enable(
    home: &Path,
    root: &Path,
    hostname: &str,
    owner: &str,
    model: &str,
    semantic: bool,
) -> Result<()> {
    let archive = selected_archive(root)?;
    let archive_id = archive.id();
    if !matches!(archive.status(), Status::Ready { .. }) {
        return Err(message(
            "Mount and unlock the selected archive before enabling remote access.",
        ));
    }
    let settings = Settings {
        hostname: hostname.to_ascii_lowercase(),
        owner: owner.into(),
        archive_id,
        model: model.into(),
        semantic,
    };
    settings.validate()?;
    let origin = settings.origin();
    let agent = LaunchAgent::new(home)?;
    let executable = env::current_exe()?;
    let launch = launch_plist(&executable)?;
    fs::create_dir_all(agent.path.parent().expect("launch agent directory"))?;
    agent.stop()?;
    std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, LOOPBACK_PORT)).map_err(|_| {
        message(format!(
            "Port {LOOPBACK_PORT} is already in use on this Mac."
        ))
    })?;
    atomic_write(
        &root.join(CONFIG_FILE),
        &serde_json::to_vec_pretty(&settings)?,
    )?;
    atomic_write(&agent.path, &launch)?;
    agent.start()?;
    println!("HERMES is configured to run in the background when you log in.");
    println!("Run: tailscale serve --bg --https={HTTPS_PORT} http://127.0.0.1:{LOOPBACK_PORT}");
    println!("Then open {origin} on your Tailscale devices.");
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct LaunchPlist<'a> {
    label: &'a str,
    program_arguments: [&'a str; 2],
    run_at_load: bool,
    keep_alive: bool,
    throttle_interval: u32,
}

fn launch_plist(executable: &Path) -> Result<Vec<u8>> {
    let executable = executable
        .to_str()
        .ok_or_else(|| message("The HERMES app path is invalid."))?;
    let mut output = Vec::new();
    plist::to_writer_xml(
        &mut output,
        &LaunchPlist {
            label: LABEL,
            program_arguments: [executable, "--remote-serve"],
            run_at_load: true,
            keep_alive: true,
            throttle_interval: 10,
        },
    )
    .map_err(|_| message("Could not create the background service configuration."))?;
    Ok(output)
}

struct LaunchAgent {
    domain: String,
    path: PathBuf,
}

impl LaunchAgent {
    fn new(home: &Path) -> Result<Self> {
        let result = Command::new("/usr/bin/id").arg("-u").output()?;
        let uid = std::str::from_utf8(&result.stdout)
            .unwrap_or_default()
            .trim();
        if !result.status.success() || uid.parse::<u32>().ok().filter(|id| *id > 0).is_none() {
            return Err(message(
                "Run remote setup as the logged-in Mac user, without sudo.",
            ));
        }
        Ok(Self {
            domain: format!("gui/{uid}"),
            path: home
                .join("Library/LaunchAgents")
                .join(format!("{LABEL}.plist")),
        })
    }

    fn stop(&self) -> Result<()> {
        let service = format!("{}/{LABEL}", self.domain);
        if Command::new("/bin/launchctl")
            .args(["print", &service])
            .output()?
            .status
            .success()
            && !Command::new("/bin/launchctl")
                .args(["bootout", &service])
                .status()?
                .success()
        {
            return Err(message("Could not stop the HERMES background service."));
        }
        Ok(())
    }

    fn start(&self) -> Result<()> {
        if !Command::new("/bin/launchctl")
            .args(["bootstrap", &self.domain])
            .arg(&self.path)
            .status()?
            .success()
        {
            return Err(message("Could not load the HERMES background service. Run setup from the logged-in Mac desktop."));
        }
        Ok(())
    }
}

fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_agent_uses_an_absolute_app_argument_and_restarts_at_login() {
        let executable = "/Applications/Hermes & Research.app/Contents/MacOS/hermes-llm";
        let xml = launch_plist(Path::new(executable)).unwrap();
        let value: plist::Value = plist::from_bytes(&xml).unwrap();
        let config = value.as_dictionary().unwrap();
        assert_eq!(config["Label"].as_string(), Some(LABEL));
        let args = config["ProgramArguments"].as_array().unwrap();
        assert_eq!(args[0].as_string(), Some(executable));
        assert_eq!(args[1].as_string(), Some("--remote-serve"));
        assert_eq!(config["RunAtLoad"].as_boolean(), Some(true));
        assert_eq!(config["KeepAlive"].as_boolean(), Some(true));
    }
}
