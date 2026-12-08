#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio;
mod desktop;
mod mcp;
mod playback;
mod project;

use actix_web::{App, HttpRequest, HttpResponse, HttpServer, middleware, web};
use project::Session;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io;
use std::sync::{Mutex, MutexGuard};

const ADDRESS: &str = "127.0.0.1:4765";
const LIMIT: usize = 45 * 1024 * 1024;

struct State {
    session: Mutex<Session>,
    rendering: Mutex<()>,
}

impl State {
    fn session(&self) -> MutexGuard<'_, Session> {
        self.session.lock().expect("session lock poisoned")
    }
}

async fn save(state: web::Data<State>, query: web::Query<RenderQuery>) -> HttpResponse {
    let project = {
        let session = state.session();
        if query.revision.is_some_and(|r| r != session.revision()) {
            return HttpResponse::Conflict()
                .json(json!({"error":"The project changed. Save it again."}));
        }
        session.project.clone()
    };
    HttpResponse::Ok()
        .insert_header((
            "Content-Disposition",
            "attachment; filename=project.adaw.json",
        ))
        .json(json!({"format":1,"project":project}))
}

#[derive(Deserialize)]
struct RenderQuery {
    revision: Option<u64>,
    download: Option<bool>,
}

async fn render(state: web::Data<State>, query: web::Query<RenderQuery>) -> HttpResponse {
    let project = {
        let session = state.session();
        if query.revision.is_some_and(|r| session.revision() != r) {
            return HttpResponse::Conflict()
                .json(json!({"error":"The project changed. Render it again."}));
        }
        session.project.clone()
    };
    let result = web::block(move || {
        let _guard = state
            .rendering
            .try_lock()
            .map_err(|_| "A render is already in progress.".to_owned())?;
        audio::render(&project)
    })
    .await;
    match result {
        Ok(Ok(bytes)) => {
            let mut response = HttpResponse::Ok();
            if query.download == Some(true) {
                response.insert_header(("Content-Disposition", "attachment; filename=mix.wav"));
            }
            response.content_type("audio/wav").body(bytes)
        }
        Ok(Err(message)) => HttpResponse::BadRequest().json(json!({"error":message})),
        Err(_) => HttpResponse::InternalServerError().finish(),
    }
}

async fn rpc(
    state: web::Data<State>,
    address: web::Data<std::net::SocketAddr>,
    body: web::Bytes,
) -> HttpResponse {
    let Ok(request) = serde_json::from_slice::<Value>(&body) else {
        return HttpResponse::BadRequest().json(json!({"jsonrpc":"2.0","id":null,
            "error":{"code":-32700,"message":"Parse error"}}));
    };
    let response = mcp::rpc(&request, |name, args| {
        let mut session = state.session();
        if name == "export_wav" || name == "save_project" {
            let revision = session.revision();
            let path = if name == "export_wav" {
                "/api/render.wav?download=true&"
            } else {
                "/api/project?"
            };
            Ok(json!({"revision":revision,
                "url":format!("http://{}{path}revision={revision}", address.get_ref())}))
        } else {
            session.execute(name, args)
        }
    });
    response.map_or_else(
        || HttpResponse::Accepted().finish(),
        |value| HttpResponse::Ok().json(value),
    )
}

fn local_request(request: &HttpRequest, address: std::net::SocketAddr) -> bool {
    let allowed_hosts = [address.to_string(), format!("localhost:{}", address.port())];
    let host = request.headers().get("Host").and_then(|v| v.to_str().ok());
    if !host.is_some_and(|h| allowed_hosts.iter().any(|allowed| h == allowed)) {
        return false;
    }
    request.headers().get("Origin").is_none_or(|value| {
        value
            .to_str()
            .is_ok_and(|origin| origin == format!("http://{}", host.unwrap()))
    })
}

fn serve(listener: std::net::TcpListener, state: web::Data<State>) -> io::Result<()> {
    let address = listener.local_addr()?;
    actix_web::rt::System::new().block_on(async {
        HttpServer::new(move || {
            App::new()
                .app_data(state.clone())
                .app_data(web::Data::new(address))
                .app_data(web::PayloadConfig::new(LIMIT))
                .wrap(middleware::DefaultHeaders::new().add(("Cache-Control", "no-store")))
                .wrap(middleware::from_fn(
                    move |req: actix_web::dev::ServiceRequest, next: middleware::Next<_>| async move {
                        if local_request(req.request(), address) {
                            Ok(next.call(req).await?.map_into_left_body())
                        } else {
                            Ok(req
                                .into_response(HttpResponse::Forbidden().finish())
                                .map_into_right_body())
                        }
                    },
                ))
                .route(
                    "/health",
                    web::get().to(|| async { HttpResponse::Ok().finish() }),
                )
                .route("/api/project", web::get().to(save))
                .route("/api/render.wav", web::get().to(render))
                .service(web::resource("/mcp").route(web::post().to(rpc)))
        })
        .workers(2)
        .listen(listener)?
        .run()
        .await
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let state = web::Data::new(State {
        session: Mutex::default(),
        rendering: Mutex::default(),
    });
    let listener = std::net::TcpListener::bind(ADDRESS);
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--headless")
    {
        return Ok(serve(listener?, state)?);
    }
    let listener = match listener {
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            std::net::TcpListener::bind("127.0.0.1:0")
        }
        result => result,
    };
    let status = match listener {
        Ok(listener) => {
            let address = listener.local_addr()?;
            let state = state.clone();
            std::thread::spawn(move || {
                if let Err(error) = serve(listener, state) {
                    eprintln!("MCP: {error}");
                }
            });
            format!("MCP · http://{address}/mcp")
        }
        Err(error) => format!("MCP unavailable at {ADDRESS} · {error}"),
    };
    if let Err(error) = desktop::run(state, status) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Agentic DAW")
            .set_description(format!("Could not open the DAW window.\n{error}"))
            .show();
        return Err(error.into());
    }
    Ok(())
}
