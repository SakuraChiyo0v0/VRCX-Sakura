use std::{
    env,
    net::{IpAddr, SocketAddr},
    str::FromStr,
    time::Duration,
};

use sqlx::{
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
    ConnectOptions, PgPool,
};

pub struct Config {
    database: PgConnectOptions,
    bind: SocketAddr,
    tokens: Vec<String>,
}

impl Config {
    pub fn from_env() -> Result<Self, &'static str> {
        let url = env::var("VRCX_SYNC_DATABASE_URL")
            .map_err(|_| "Set VRCX_SYNC_DATABASE_URL to the PostgreSQL connection URL")?;
        let database = PgConnectOptions::from_str(&url)
            .map_err(|_| "VRCX_SYNC_DATABASE_URL is not a valid PostgreSQL connection URL")?;
        let host = database.get_host();
        let is_loopback = host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<IpAddr>()
                .is_ok_and(|address| address.is_loopback());
        let database = if is_loopback {
            database
        } else {
            database.ssl_mode(PgSslMode::VerifyFull)
        }
        .disable_statement_logging();

        let bind = validate_bind(
            env::var("VRCX_SYNC_BIND")
                .as_deref()
                .unwrap_or("127.0.0.1:5278"),
        )?;
        let tokens = env::var("VRCX_SYNC_DEVICE_TOKENS")
            .map_err(|_| "Set VRCX_SYNC_DEVICE_TOKENS to the list of device credentials")?;
        let tokens: Vec<_> = tokens
            .split(',')
            .map(str::trim)
            .map(str::to_owned)
            .collect();
        if tokens.len() > 128 || tokens.iter().any(|token| !valid_token(token)) {
            return Err(
                "VRCX_SYNC_DEVICE_TOKENS requires 1–128 URL-safe tokens of 32–256 characters",
            );
        }
        Ok(Self {
            database,
            bind,
            tokens,
        })
    }

    pub fn bind_address(&self) -> SocketAddr {
        self.bind
    }

    pub fn tokens(self) -> Vec<String> {
        self.tokens
    }

    pub async fn connect(&self) -> Result<PgPool, &'static str> {
        PgPoolOptions::new()
            .max_connections(8)
            .acquire_timeout(Duration::from_secs(10))
            .connect_with(self.database.clone())
            .await
            .map_err(|_| {
                "Cannot connect to PostgreSQL. Check connection details and TLS certificate"
            })
    }
}

fn validate_bind(value: &str) -> Result<SocketAddr, &'static str> {
    value
        .parse()
        .map_err(|_| "VRCX_SYNC_BIND is not a valid socket address")
}

fn valid_token(token: &str) -> bool {
    (32..=256).contains(&token.len())
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}
