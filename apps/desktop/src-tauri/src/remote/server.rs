use super::{Settings, LOOPBACK_PORT};
use crate::{
    archive::{ArchiveIndex, Location, Status},
    archive_chat::{self, Question},
    error::{message, Result},
};
use futures_util::stream;
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, Full, Limited, StreamBody};
use hyper::{
    body::{Bytes, Frame, Incoming},
    header::{self, HeaderMap, HeaderName},
    server::conn::http1,
    service::service_fn,
    Method, Request, Response, StatusCode,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::Deserialize;
use serde_json::json;
use std::{
    convert::Infallible,
    net::Ipv4Addr,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::{mpsc, Semaphore},
};
use tokio_util::sync::CancellationToken;

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const MAX_BODY: usize = 24 * 1024;

type Reply = Response<UnsyncBoxBody<Bytes, Infallible>>;

struct Remote {
    root: PathBuf,
    authority: String,
    origin: String,
    settings: Settings,
    client: reqwest::Client,
    index: Arc<Mutex<ArchiveIndex>>,
    active: Arc<Semaphore>,
}

impl Remote {
    fn new(root: PathBuf, settings: Settings) -> Result<Self> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            root,
            authority: settings.authority(),
            origin: settings.origin(),
            settings,
            client,
            index: Default::default(),
            active: Arc::new(Semaphore::new(1)),
        })
    }

    fn authorized(&self, headers: &HeaderMap) -> bool {
        // Tailscale Serve overwrites these headers before proxying on loopback.
        // This trusts the software on the Mac that can connect to loopback.
        header_is(headers, header::HOST, &self.authority)
            && header_is(headers, "x-forwarded-proto", "https")
            && header_is(headers, "tailscale-user-login", &self.settings.owner)
            && !headers.contains_key("tailscale-funnel-request")
    }

    fn archive(&self) -> Result<Location> {
        let selected = archive_chat::selected_archive(&self.root)?;
        if selected.id() != self.settings.archive_id {
            return Err(message(
                "The selected archive changed. Re-enable remote access on the Mac to use it.",
            ));
        }
        match selected.status() {
            Status::Ready { location, .. } => Ok(location),
            _ => Err(message(
                "The archive is unavailable. Mount and unlock its SSD on the Mac.",
            )),
        }
    }

    async fn handle(self: Arc<Self>, request: Request<Incoming>) -> Reply {
        if !self.authorized(request.headers()) {
            return problem(
                StatusCode::FORBIDDEN,
                "Open this URL on a device signed in to the authorized Tailscale account.",
            );
        }
        if request.uri().query().is_some() {
            return problem(
                StatusCode::BAD_REQUEST,
                "Use the Anamnesis page to submit your question.",
            );
        }
        match (request.method(), request.uri().path()) {
            (&Method::GET, "/") => asset("text/html; charset=utf-8", include_str!("index.html")),
            (&Method::GET, "/remote.css") => {
                asset("text/css; charset=utf-8", include_str!("remote.css"))
            }
            (&Method::GET, "/remote.js") => {
                asset("text/javascript; charset=utf-8", include_str!("remote.js"))
            }
            (&Method::POST, "/api/ask") => self.ask(request).await,
            _ => problem(StatusCode::NOT_FOUND, "This page does not exist."),
        }
    }

    async fn ask(self: Arc<Self>, request: Request<Incoming>) -> Reply {
        if !header_is(request.headers(), header::ORIGIN, &self.origin) {
            return problem(
                StatusCode::FORBIDDEN,
                "Submit questions from the Anamnesis page.",
            );
        }
        if !header_is(request.headers(), header::CONTENT_TYPE, "application/json") {
            return problem(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "Send the question as JSON.",
            );
        }
        let body = tokio::time::timeout(
            Duration::from_secs(5),
            Limited::new(request.into_body(), MAX_BODY).collect(),
        )
        .await;
        let Ok(Ok(body)) = body else {
            return problem(
                StatusCode::BAD_REQUEST,
                "The question could not be read within the request limits.",
            );
        };
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Ask {
            question: String,
        }
        let Ok(input) = serde_json::from_slice::<Ask>(&body.to_bytes()) else {
            return problem(StatusCode::BAD_REQUEST, "Enter a question.");
        };
        let question = match Question::new(
            self.settings.model.clone(),
            input.question,
            self.settings.semantic,
        ) {
            Ok(question) => question,
            Err(error) => return problem(StatusCode::BAD_REQUEST, &error.to_string()),
        };
        let Ok(permit) = self.active.clone().try_acquire_owned() else {
            return problem(
                StatusCode::TOO_MANY_REQUESTS,
                "An archive question is already running. Try again shortly.",
            );
        };

        // The archive pipeline bounds the number of progress events, citations
        // and the model response. Only one producer is allowed at a time.
        let (sender, receiver) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let guard = cancel.clone().drop_guard();
        tokio::spawn(async move {
            let _permit = permit;
            let archive = self.clone();
            let outcome = async {
                let location = tokio::task::spawn_blocking(move || archive.archive())
                    .await
                    .map_err(|_| message("Archive access was interrupted."))??;
                let events = sender.clone();
                archive_chat::answer(
                    &self.client,
                    self.index.clone(),
                    location,
                    question,
                    move |event| events.send(event).map_err(|_| message("Browser closed.")),
                    &cancel,
                )
                .await
            }
            .await;
            let event = match outcome {
                Ok(()) => json!({"done":true}),
                Err(error) => json!({"error":error.to_string()}),
            };
            let _ = sender.send(event);
        });
        let frames = stream::unfold((receiver, guard), |(mut receiver, guard)| async move {
            let event = receiver.recv().await?;
            let mut line = event.to_string();
            line.push('\n');
            Some((Ok(Frame::data(Bytes::from(line))), (receiver, guard)))
        });
        reply(
            StatusCode::OK,
            "application/x-ndjson; charset=utf-8",
            StreamBody::new(frames).boxed_unsync(),
        )
    }
}

fn header_is(
    headers: &HeaderMap,
    header: impl hyper::header::AsHeaderName,
    expected: &str,
) -> bool {
    let values = headers.get_all(header);
    let mut values = values.iter();
    values
        .next()
        .is_some_and(|value| value.as_bytes() == expected.as_bytes())
        && values.next().is_none()
}

fn asset(content_type: &'static str, content: &'static str) -> Reply {
    reply(
        StatusCode::OK,
        content_type,
        Full::new(Bytes::from_static(content.as_bytes())).boxed_unsync(),
    )
}

fn problem(status: StatusCode, error: &str) -> Reply {
    reply(
        status,
        "application/json",
        Full::new(Bytes::from(json!({"error":error}).to_string())).boxed_unsync(),
    )
}

fn reply(
    status: StatusCode,
    content_type: &'static str,
    body: UnsyncBoxBody<Bytes, Infallible>,
) -> Reply {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::CONTENT_SECURITY_POLICY, CSP)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::X_FRAME_OPTIONS, "DENY")
        .header(header::REFERRER_POLICY, "no-referrer")
        .header(
            HeaderName::from_static("cross-origin-resource-policy"),
            "same-origin",
        )
        .body(body)
        .expect("static response headers")
}

pub(super) async fn serve(root: PathBuf, settings: Settings) -> Result<()> {
    let app = Arc::new(Remote::new(root, settings)?);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, LOOPBACK_PORT))
        .await
        .map_err(|_| message(format!("Could not listen on 127.0.0.1:{LOOPBACK_PORT}. Check whether the port is already in use.")))?;
    listen(listener, app).await
}

async fn listen(listener: TcpListener, app: Arc<Remote>) -> Result<()> {
    let connections = Arc::new(Semaphore::new(32));
    loop {
        let permit = connections
            .clone()
            .acquire_owned()
            .await
            .expect("connection limit open");
        let (socket, _) = listener.accept().await?;
        let app = app.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(10))
                .serve_connection(
                    TokioIo::new(socket),
                    service_fn(move |request| {
                        let app = app.clone();
                        async move { Ok::<_, Infallible>(app.handle(request).await) }
                    }),
                )
                .await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path};
    use tempfile::tempdir;

    const OWNER: &str = "owner@example.test";
    const AUTHORITY: &str = "hermes.example.ts.net:7443";
    const ORIGIN: &str = "https://hermes.example.ts.net:7443";

    fn select(root: &Path, drive: &Path) -> Location {
        fs::create_dir_all(drive).unwrap();
        let archive = Location::select(drive, root.parent().unwrap(), root, true).unwrap();
        archive.save(root).unwrap();
        archive
    }

    #[tokio::test]
    async fn serves_only_https_owner_requests_and_stops_at_an_archive_switch() {
        let fixture = tempdir().unwrap();
        let root = fixture.path().join("app");
        fs::create_dir(&root).unwrap();
        let drive = fixture.path().join("archive-volume");
        let archive = select(&root, &drive);
        let state = Arc::new(
            Remote::new(
                root.clone(),
                Settings {
                    hostname: "hermes.example.ts.net".into(),
                    owner: OWNER.into(),
                    model: "qwen3:4b-instruct".into(),
                    archive_id: archive.id(),
                    semantic: false,
                },
            )
            .unwrap(),
        );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(listen(listener, state.clone()));
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let owner_get = |path: &str| {
            client
                .get(format!("{base}{path}"))
                .header(header::HOST, AUTHORITY)
                .header("x-forwarded-proto", "https")
                .header("tailscale-user-login", OWNER)
        };
        let ask = |origin: &str| {
            client
                .post(format!("{base}/api/ask"))
                .header(header::HOST, AUTHORITY)
                .header("x-forwarded-proto", "https")
                .header("tailscale-user-login", OWNER)
                .header(header::ORIGIN, origin)
        };

        for request in [
            client.get(&base),
            client
                .get(&base)
                .header(header::HOST, AUTHORITY)
                .header("x-forwarded-proto", "https"),
            client
                .get(&base)
                .header(header::HOST, AUTHORITY)
                .header("x-forwarded-proto", "https")
                .header("tailscale-user-login", "other@example.test"),
            client
                .get(&base)
                .header(header::HOST, AUTHORITY)
                .header("tailscale-user-login", OWNER)
                .header("x-forwarded-proto", "http"),
            client
                .get(&base)
                .header(header::HOST, "other.example.ts.net:7443")
                .header("tailscale-user-login", OWNER)
                .header("x-forwarded-proto", "https"),
            owner_get("/").header("tailscale-user-login", OWNER),
            owner_get("/").header("tailscale-funnel-request", "?1"),
            ask("https://other.example.ts.net:7443").json(&json!({"question":"test"})),
        ] {
            let response = request.send().await.unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        }

        let page = owner_get("/").send().await.unwrap();
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(page.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(page.headers()[header::CONTENT_SECURITY_POLICY], CSP);
        assert!(page.text().await.unwrap().contains("Ask your archive"));
        assert_eq!(
            owner_get("/mcp").send().await.unwrap().status(),
            StatusCode::NOT_FOUND
        );

        let request = || ask(ORIGIN).json(&json!({"question":"needle"}));
        let permit = state.active.clone().acquire_owned().await.unwrap();
        assert_eq!(
            request().send().await.unwrap().status(),
            StatusCode::TOO_MANY_REQUESTS
        );
        drop(permit);
        assert_eq!(
            ask(ORIGIN)
                .json(&json!({"question":"needle","model":"qwen:cloud"}))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            ask(ORIGIN)
                .json(&json!({"question":"x".repeat(MAX_BODY)}))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );

        let answer = request().send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        assert!(answer.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("application/x-ndjson"));
        let body = answer.text().await.unwrap();
        assert!(body.contains("\"archive_sources\":[]"));
        assert!(body.contains("I couldn’t find a relevant passage"));
        assert!(body.ends_with("{\"done\":true}\n"));

        fs::rename(&drive, fixture.path().join("ejected")).unwrap();
        assert!(request()
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
            .contains("Mount and unlock"));
        select(&root, &fixture.path().join("different-volume"));
        let body = request().send().await.unwrap().text().await.unwrap();
        assert!(body.contains("The selected archive changed"));
        assert!(!body.contains("archive_sources"));
        server.abort();
    }
}
