use crate::{
    error::{message, Result},
    remote::{self, HTTPS_PORT, LOOPBACK_PORT},
};
use serde::Serialize;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum Status {
    Missing,
    Disconnected,
    Connected {
        hostname: String,
        owner: String,
        https_ready: bool,
        url: Option<String>,
    },
}

struct Identity {
    hostname: String,
    owner: String,
    https_ready: bool,
}

impl Identity {
    fn from_status(value: &Value) -> Option<Self> {
        if value["BackendState"] != "Running" {
            return None;
        }
        let hostname = value["Self"]["DNSName"]
            .as_str()?
            .trim_end_matches('.')
            .to_ascii_lowercase();
        let labels: Vec<_> = hostname.split('.').collect();
        if labels.len() != 4
            || !hostname.ends_with(".ts.net")
            || !labels[..2].iter().all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
                    })
            })
        {
            return None;
        }
        let uid = value["Self"]["UserID"].as_u64()?.to_string();
        let owner = value["User"][uid]["LoginName"].as_str()?.to_owned();
        if owner.is_empty()
            || owner.len() > 254
            || !owner.bytes().all(|c| c.is_ascii_graphic() && c != b',')
        {
            return None;
        }
        let https_ready = value["CertDomains"].as_array().is_some_and(|domains| {
            domains
                .iter()
                .any(|domain| domain.as_str() == Some(&hostname))
        });
        Some(Self {
            hostname,
            owner,
            https_ready,
        })
    }

    fn authority(&self) -> String {
        format!("{}:{HTTPS_PORT}", self.hostname)
    }

    fn url(&self) -> String {
        format!("https://{}", self.authority())
    }
}

fn executable() -> Option<PathBuf> {
    [
        "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        "/usr/local/bin/tailscale",
        "/opt/homebrew/bin/tailscale",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|path| path.is_file())
}

async fn cli(path: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let mut process = Command::new(path);
    process
        .env("TAILSCALE_BE_CLI", "1")
        .args(args)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let result = timeout(Duration::from_secs(15), process.output()).await
        .map_err(|_| message("Tailscale did not respond. Check that it is connected and that HTTPS certificates are enabled."))??;
    if !result.status.success() {
        return Err(message("Tailscale could not complete the request. Open Tailscale, check your sign-in and HTTPS settings, then retry."));
    }
    Ok(result.stdout)
}

async fn identity(path: &Path) -> Result<Option<Identity>> {
    let output = cli(path, &["status", "--json", "--peers=false"]).await?;
    let value: Value = serde_json::from_slice(&output)?;
    Ok(Identity::from_status(&value))
}

#[derive(Debug, PartialEq)]
enum Route {
    Free,
    Anamnesis,
    Occupied,
}

fn route(value: &Value, host: &str) -> Route {
    let port = HTTPS_PORT.to_string();
    let suffix = format!(":{port}");
    let authority = format!("{host}{suffix}");
    let uses_port = |entry: &Value| {
        !entry["TCP"][&port].is_null()
            || ["Web", "AllowFunnel"].iter().any(|field| {
                entry[field]
                    .as_object()
                    .is_some_and(|map| map.keys().any(|key| key.ends_with(&suffix)))
            })
    };
    if value["Foreground"]
        .as_object()
        .is_some_and(|configs| configs.values().any(uses_port))
    {
        return Route::Occupied;
    }
    if !uses_port(value) {
        return Route::Free;
    }
    let web = value["Web"].as_object();
    let handlers = value["Web"][&authority]["Handlers"].as_object();
    let tcp = &value["TCP"][&port];
    if value["AllowFunnel"].as_object().is_some_and(|map| {
        map.iter()
            .any(|(key, enabled)| key.ends_with(&suffix) && enabled != false)
    }) || web.is_none_or(|web| {
        web.keys()
            .any(|key| key.ends_with(&suffix) && key != &authority)
    }) || handlers.is_none_or(|map| {
        map.len() != 1 || map.get("/").is_none_or(|root| root["Proxy"] != loopback())
    }) || tcp["HTTPS"] != true
        || tcp["HTTP"] == true
        || tcp["TCPForward"]
            .as_str()
            .is_some_and(|target| !target.is_empty())
    {
        return Route::Occupied;
    }
    Route::Anamnesis
}

fn loopback() -> String {
    format!("http://127.0.0.1:{LOOPBACK_PORT}")
}

async fn current_route(path: &Path, identity: &Identity) -> Result<Route> {
    let output = cli(path, &["serve", "status", "--json"]).await?;
    let value: Value = serde_json::from_slice(&output)?;
    if !value.is_null() && !value.is_object() {
        return Err(message(
            "Could not verify Tailscale’s current Serve routes.",
        ));
    }
    Ok(route(&value, &identity.hostname))
}

async fn reachable(client: &reqwest::Client, identity: &Identity) -> bool {
    client
        .get(loopback())
        .header("Host", identity.authority())
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", &identity.owner)
        .timeout(Duration::from_secs(1))
        .send()
        .await
        .is_ok_and(|response| {
            response.status().is_success()
                && response.headers().contains_key("content-security-policy")
        })
}

pub(crate) async fn status(home: &Path, root: &Path, client: &reqwest::Client) -> Result<Status> {
    let Some(path) = executable() else {
        return Ok(Status::Missing);
    };
    let Some(identity) = identity(&path).await? else {
        return Ok(Status::Disconnected);
    };
    let url = if identity.https_ready
        && remote::matches_archive(home, root, &identity.hostname, &identity.owner)?
        && current_route(&path, &identity).await? == Route::Anamnesis
        && reachable(client, &identity).await
    {
        Some(identity.url())
    } else {
        None
    };
    Ok(Status::Connected {
        hostname: identity.hostname,
        owner: identity.owner,
        https_ready: identity.https_ready,
        url,
    })
}

pub(crate) async fn enable(
    home: PathBuf,
    root: PathBuf,
    client: &reqwest::Client,
    model: String,
    approved_owner: &str,
) -> Result<String> {
    let path = executable().ok_or_else(|| message("Install Tailscale first."))?;
    let identity = identity(&path)
        .await?
        .ok_or_else(|| message("Connect Tailscale on this Mac first."))?;
    if identity.owner != approved_owner {
        return Err(message(
            "The Tailscale account changed. Check the connection and try again.",
        ));
    }
    if !identity.https_ready {
        return Err(message(
            "Enable HTTPS certificates in Tailscale DNS settings, then check the connection again.",
        ));
    }
    if current_route(&path, &identity).await? == Route::Occupied {
        return Err(message("Tailscale port 7443 already serves something else. Free that port in Tailscale before enabling Anamnesis."));
    }
    let host = identity.hostname.clone();
    let owner = identity.owner.clone();
    let origin = tokio::task::spawn_blocking(move || {
        remote::enable(&home, &root, &host, &owner, &model, false)
    })
    .await
    .map_err(|_| message("The Anamnesis background service setup was interrupted."))??;
    let mut started = false;
    for _ in 0..20 {
        if reachable(client, &identity).await {
            started = true;
            break;
        }
        sleep(Duration::from_millis(150)).await;
    }
    if !started {
        return Err(message("The Anamnesis background service did not start. Check System Settings → General → Login Items & Extensions and retry."));
    }
    match current_route(&path, &identity).await? {
        Route::Anamnesis => return Ok(origin),
        Route::Occupied => return Err(message(
            "Another service started using Tailscale port 7443. Anamnesis did not change that route.",
        )),
        Route::Free => {}
    }
    cli(&path, &["serve", "--bg", "--https=7443", &loopback()]).await?;
    if current_route(&path, &identity).await? != Route::Anamnesis {
        return Err(message(
            "Tailscale did not confirm the private Anamnesis route.",
        ));
    }
    Ok(origin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_reuses_the_exact_private_anamnesis_route() {
        let host = "mini.example.ts.net";
        assert_eq!(route(&Value::Null, host), Route::Free);
        assert_eq!(
            route(&json!({"TCP":{"443":{"HTTPS":true}}}), host),
            Route::Free
        );
        let matching = json!({
            "TCP":{"7443":{"HTTPS":true}},
            "Web":{"mini.example.ts.net:7443":{"Handlers":{"/":{"Proxy":loopback()}}}}
        });
        assert_eq!(route(&matching, host), Route::Anamnesis);
        let mut public = matching.clone();
        public["AllowFunnel"] = json!({"mini.example.ts.net:7443":true});
        assert_eq!(route(&public, host), Route::Occupied);
        let mut conflicting = matching;
        conflicting["Web"]["mini.example.ts.net:7443"]["Handlers"] =
            json!({"/other":{"Proxy":loopback()}});
        assert_eq!(route(&conflicting, host), Route::Occupied);
        assert_eq!(
            route(
                &json!({"Foreground":{"other":{"TCP":{"7443":{"HTTPS":true}}}}}),
                host
            ),
            Route::Occupied
        );
    }

    #[test]
    fn uses_only_the_connected_macs_actual_login_and_certificate_name() {
        let mut data = json!({"BackendState":"Running","Self":{"DNSName":"mini.example.ts.net.","UserID":5},"User":{"5":{"LoginName":"owner@example.test"}},"CertDomains":["mini.example.ts.net"]});
        let identity = Identity::from_status(&data).unwrap();
        assert_eq!(identity.owner, "owner@example.test");
        assert!(identity.https_ready);
        data["Self"]["DNSName"] = json!("mini.example.ts.net./evil");
        assert!(Identity::from_status(&data).is_none());
    }
}
