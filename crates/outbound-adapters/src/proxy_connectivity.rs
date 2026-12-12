use async_trait::async_trait;
use vrcx_0_application_core::{Error, ProxyConnectivityPort};
use vrcx_0_vrchat_client::web_client::{WebClient, WebExecuteRequest};

const VRC_STATUS_TEST_URL: &str = "https://status.vrchat.com/api/v2/status.json";

pub struct ProxyConnectivityAdapter;

impl ProxyConnectivityAdapter {
    /// Open the transport for a speech WebSocket using the application proxy.
    pub async fn connect_speech_stream(
        proxy: Option<&str>,
    ) -> Result<tokio::net::TcpStream, Error> {
        vrcx_0_vrchat_client::realtime::resolve_tcp_stream("speech.platform.bing.com", 443, proxy)
            .await
            .map_err(|_| Error::WebClient("Speech connection failed".into()))
    }
}

#[async_trait]
impl ProxyConnectivityPort for ProxyConnectivityAdapter {
    async fn execute(
        &self,
        normalized_proxy: Option<String>,
        app_version: &str,
    ) -> Result<(i32, String), Error> {
        let client = WebClient::new(normalized_proxy, None, app_version)
            .map_err(|error| Error::WebClient(error.to_string()))?;
        let request = WebExecuteRequest::new(VRC_STATUS_TEST_URL.into(), "GET".into());
        client
            .execute(request)
            .await
            .map_err(|error| Error::WebClient(error.to_string()))
    }
}
