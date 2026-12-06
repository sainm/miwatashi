//! Request identity boundary. The local demo identity is only used outside
//! authenticated requests; shared mode never falls back when credentials fail.
use std::{collections::HashSet, env, io, sync::Arc};

use axum::{
    Router,
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use sqlx::PgPool;

const LOCAL_SUBJECT: &str = "local-user";
const MAX_PROFILES: usize = 256;
const TOKEN_LEN: usize = 64;
tokio::task_local! { static REQUEST_SUBJECT: String; }

pub fn authenticated_subject() -> Option<String> {
    REQUEST_SUBJECT.try_with(Clone::clone).ok().filter(|value| value != LOCAL_SUBJECT)
}

pub fn subject() -> String {
    REQUEST_SUBJECT.try_with(Clone::clone).unwrap_or_else(|_| LOCAL_SUBJECT.to_owned())
}

#[derive(Clone)]
pub(crate) struct Identity {
    pool: PgPool,
    profiles: Option<Arc<Vec<Profile>>>,
}

struct Profile {
    subject: String,
    digest: [u8; 32],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProfileConfig {
    subject_id: String,
    token_sha256: String,
}

impl Identity {
    pub fn from_env(pool: PgPool) -> io::Result<Self> {
        let mode = env::var_os("MIWATASHI_AUTH_MODE");
        match mode.as_deref().map(|value| value.to_str()) {
            None | Some(Some("local")) => {
                if env::var_os("MIWATASHI_AUTH_PROFILES").is_some() { return Err(config_error()); }
                Ok(Self { pool, profiles: None })
            }
            Some(Some("shared")) => {
                let profiles = env::var("MIWATASHI_AUTH_PROFILES").map_err(|_| config_error())?;
                Self::shared(pool, &profiles)
            }
            _ => Err(config_error()),
        }
    }

    pub(crate) fn shared(pool: PgPool, profiles: &str) -> io::Result<Self> {
        if profiles.len() > MAX_PROFILES * 240 { return Err(config_error()); }
        let configs: Vec<ProfileConfig> = serde_json::from_str(profiles).map_err(|_| config_error())?;
        if configs.is_empty() || configs.len() > MAX_PROFILES { return Err(config_error()); }
        let mut subjects = HashSet::new();
        let mut digests = HashSet::new();
        let mut checked = Vec::with_capacity(configs.len());
        for config in configs {
            if config.subject_id == LOCAL_SUBJECT
                || crate::support::validate_identifier(&config.subject_id, "subjectId").is_err()
                || !subjects.insert(config.subject_id.clone())
            { return Err(config_error()); }
            let digest = decode_digest(&config.token_sha256).ok_or_else(config_error)?;
            if !digests.insert(digest) { return Err(config_error()); }
            checked.push(Profile { subject: config.subject_id, digest });
        }
        Ok(Self { pool, profiles: Some(Arc::new(checked)) })
    }

    pub fn protect(self, api: Router) -> Router {
        api.layer(middleware::from_fn_with_state(self, authenticate))
    }
}

fn config_error() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "MIWATASHI_AUTH_MODE / MIWATASHI_AUTH_PROFILES の設定が不正です。")
}

fn decode_digest(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) { return None; }
    let mut digest = [0; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(digest)
}

fn bearer(req: &Request) -> Option<&str> {
    let mut headers = req.headers().get_all(header::AUTHORIZATION).iter();
    let value = headers.next()?.to_str().ok()?;
    if headers.next().is_some() { return None; }
    let (scheme, token) = value.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("Bearer") && token.len() == TOKEN_LEN
        && token.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        Some(token)
    } else {
        None
    }
}

fn reject() -> Response {
    (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, "Bearer"), (header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({"code":"session_required", "error":"有効な認証が必要です。"}))).into_response()
}

async fn authenticate(State(state): State<Identity>, mut req: Request, next: Next) -> Response {
    let Some(profiles) = state.profiles else {
        return REQUEST_SUBJECT.scope(LOCAL_SUBJECT.to_owned(), next.run(req)).await;
    };
    let Some(token) = bearer(&req) else { return reject(); };
    let digest: [u8; 32] = Sha256::digest(token.as_bytes()).into();
    let mut matched = None;
    for profile in profiles.iter() {
        if bool::from(profile.digest.ct_eq(&digest)) {
            matched = Some(profile.subject.as_str());
        }
    }
    let Some(subject) = matched else { return reject(); };
    let registered = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM subjects WHERE id = $1 AND kind = 'user')"
    ).bind(subject).fetch_one(&state.pool).await;
    match registered {
        Ok(true) => {},
        Ok(false) => return reject(),
        Err(_) => return (StatusCode::SERVICE_UNAVAILABLE, [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({"code":"storage_failed","error":"認証状態を確認できません。"}))).into_response(),
    }
    req.headers_mut().remove(header::AUTHORIZATION);
    let mut result = REQUEST_SUBJECT.scope(subject.to_owned(), next.run(req)).await;
    result.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    result
}
