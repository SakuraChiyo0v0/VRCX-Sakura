use std::{path::PathBuf, sync::Arc};

use serde_json::Value;
use vrcx_0_application::social::{
    AuthenticatedRuntimeAuthProbe, AuthenticatedRuntimeLifecycleTrail,
    AuthenticatedRuntimeProbeFuture,
};
use vrcx_0_application_core::WebClient;
use vrcx_0_contracts::vrchat_api::{VrchatResponse, VrchatScope};
use vrcx_0_persistence::DatabaseService;
use vrcx_0_vrchat_protocol::auth::login::{
    interpret_cookie_probe_current_user_response, CookieProbeResult,
};

pub struct VrchatAuthenticatedRuntimeAuthProbe {
    web: Arc<WebClient>,
    collector_owner: Option<String>,
}

impl VrchatAuthenticatedRuntimeAuthProbe {
    pub fn new(web: Arc<WebClient>) -> Self {
        Self {
            web,
            collector_owner: None,
        }
    }

    pub fn with_collector_owner(mut self, owner: Option<String>) -> Self {
        self.collector_owner = owner;
        self
    }
}

fn collector_probe_status(
    response: VrchatResponse,
    owner: &str,
) -> vrcx_0_application_core::Result<i32> {
    match interpret_cookie_probe_current_user_response(response, owner) {
        // The transport supervisor consumes the HTTP status alone. VRChat can reply
        // with HTTP 200 even if an expired session requires an interactive challenge.
        Ok(
            CookieProbeResult::RequiresTwoFactor(_)
            | CookieProbeResult::UserMismatch { .. }
            | CookieProbeResult::MissingCredentials(_),
        ) => Ok(401),
        Ok(
            CookieProbeResult::Authenticated { response, .. }
            | CookieProbeResult::Rejected { response, .. },
        ) => Ok(response.status),
        Err(_) => Err(vrcx_0_application_core::Error::Custom(
            "Invalid collector session response".into(),
        )),
    }
}

impl AuthenticatedRuntimeAuthProbe for VrchatAuthenticatedRuntimeAuthProbe {
    fn probe<'a>(&'a self, endpoint: &'a str) -> AuthenticatedRuntimeProbeFuture<'a> {
        Box::pin(async move {
            let response = self
                .web
                .execute_api(
                    vrcx_0_vrchat_protocol::auth::current_user_get_input(endpoint.to_string()),
                    VrchatScope::Vrchat,
                )
                .await?;
            match self.collector_owner.as_deref() {
                Some(owner) => collector_probe_status(response, owner),
                None => Ok(response.status),
            }
        })
    }
}

pub struct LocalAuthenticatedRuntimeLifecycleTrail {
    db_path: PathBuf,
}

impl LocalAuthenticatedRuntimeLifecycleTrail {
    pub fn new(db: &DatabaseService) -> Self {
        Self {
            db_path: db.db_path().to_path_buf(),
        }
    }
}

impl AuthenticatedRuntimeLifecycleTrail for LocalAuthenticatedRuntimeLifecycleTrail {
    fn record(&self, kind: &str, fields: Value) {
        crate::realtime_lifecycle_log::record(&self.db_path, kind, fields);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrcx_0_contracts::vrchat_api::vrchat_response;

    #[test]
    fn collector_revalidates_the_account_and_two_factor_state_after_connection_loss() {
        let probe = |status, body: &str| {
            collector_probe_status(vrchat_response(status, body.to_owned()), "usr_test")
        };
        assert_eq!(probe(200, r#"{"id":"usr_test"}"#).unwrap(), 200);
        assert_eq!(probe(200, r#"{"id":"usr_other"}"#).unwrap(), 401);
        assert_eq!(
            probe(200, r#"{"requiresTwoFactorAuth":["totp"]}"#).unwrap(),
            401
        );
        assert_eq!(probe(429, "{}").unwrap(), 429);
        assert_eq!(probe(403, "{}").unwrap(), 403);
        assert!(probe(200, "malformed").is_err());
    }
}
