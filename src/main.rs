mod audio;
mod mcp;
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

#[derive(Deserialize)]
struct Operation {
    action: String,
    #[serde(default = "empty_object")]
    args: Value,
}

fn empty_object() -> Value {
    json!({})
}

async fn snapshot(state: web::Data<State>) -> HttpResponse {
    HttpResponse::Ok().json(state.session().snapshot())
}

async fn operation(state: web::Data<State>, op: web::Json<Operation>) -> HttpResponse {
    match state.session().execute(&op.action, &op.args) {
        Ok(value) => HttpResponse::Ok().json(value),
        Err(message) => HttpResponse::BadRequest().json(json!({"error":message})),
    }
}

async fn save(state: web::Data<State>, query: web::Query<RenderQuery>) -> HttpResponse {
    let project = {
        let session = state.session();
        if query.revision.is_some_and(|r| r != session.revision()) {
            return HttpResponse::Conflict()
                .json(json!({"error":"Le projet a changé. Relancez l’enregistrement."}));
        }
        session.project.clone()
    };
    HttpResponse::Ok()
        .insert_header((
            "Content-Disposition",
            "attachment; filename=projet.adaw.json",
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
                .json(json!({"error":"Le projet a changé. Relancez le rendu."}));
        }
        session.project.clone()
    };
    let result = web::block(move || {
        let _guard = state
            .rendering
            .try_lock()
            .map_err(|_| "Un rendu est déjà en cours.".to_owned())?;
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

async fn rpc(state: web::Data<State>, body: web::Bytes) -> HttpResponse {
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
                "url":format!("http://{ADDRESS}{path}revision={revision}")}))
        } else {
            session.execute(name, args)
        }
    });
    response.map_or_else(
        || HttpResponse::Accepted().finish(),
        |value| HttpResponse::Ok().json(value),
    )
}

fn local_request(request: &HttpRequest) -> bool {
    let allowed_hosts = [ADDRESS, "localhost:4765"];
    let host = request.headers().get("Host").and_then(|v| v.to_str().ok());
    if !host.is_some_and(|h| allowed_hosts.contains(&h)) {
        return false;
    }
    request.headers().get("Origin").is_none_or(|value| {
        value
            .to_str()
            .is_ok_and(|origin| origin == format!("http://{}", host.unwrap()))
    })
}

fn asset(body: &'static str, mime: &'static str) -> HttpResponse {
    HttpResponse::Ok().content_type(mime).body(body)
}

fn main() -> io::Result<()> {
    actix_web::rt::System::new().block_on(async {
        let state = web::Data::new(State { session: Mutex::default(), rendering: Mutex::default() });
        let server = HttpServer::new(move || App::new()
            .app_data(state.clone())
            .app_data(web::JsonConfig::default().limit(LIMIT))
            .app_data(web::PayloadConfig::new(LIMIT))
            .wrap(middleware::DefaultHeaders::new()
                .add(("Cache-Control","no-store"))
                .add(("X-Content-Type-Options","nosniff"))
                .add(("Content-Security-Policy","default-src 'self'; style-src 'self' 'unsafe-inline'; media-src 'self' blob:; object-src 'none'; frame-ancestors 'none'")))
            .wrap(middleware::Condition::new(true, middleware::from_fn(
                |req: actix_web::dev::ServiceRequest, next: middleware::Next<_>| async move {
                    if local_request(req.request()) {
                        Ok(next.call(req).await?.map_into_left_body())
                    } else {
                        Ok(req.into_response(HttpResponse::Forbidden().finish()).map_into_right_body())
                    }
                }
            )))
            .route("/", web::get().to(|| async { asset(include_str!("../web/index.html"), "text/html; charset=utf-8") }))
            .route("/app.js", web::get().to(|| async { asset(include_str!("../web/app.js"), "text/javascript; charset=utf-8") }))
            .route("/style.css", web::get().to(|| async { asset(include_str!("../web/style.css"), "text/css; charset=utf-8") }))
            .route("/api/state", web::get().to(snapshot))
            .route("/api/action", web::post().to(operation))
            .route("/api/project", web::get().to(save))
            .route("/api/render.wav", web::get().to(render))
            .service(web::resource("/mcp").route(web::post().to(rpc)))
        ).workers(2).bind(ADDRESS)?;
        println!("Agentic DAW — http://{ADDRESS} (MCP : /mcp)");
        server.run().await
    })
}
