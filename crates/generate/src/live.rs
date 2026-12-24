//! The real connection.

use std::io::Read;
use std::time::Duration;

use crate::Transport;

pub struct Https(ureq::Agent);

impl Default for Https {
    fn default() -> Self {
        let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::Rustls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            // statuses are read by the caller, which has the service's own message
            .http_status_as_error(false)
            // a redirect could carry a request somewhere else; downloads name their final address
            .max_redirects(3)
            .redirect_auth_headers(ureq::config::RedirectAuthHeaders::Never)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(Duration::from_secs(300)))
            .user_agent("GradespaceVideo")
            .build();
        Self(config.into())
    }
}

fn read(response: ureq::http::Response<ureq::Body>, most: u64) -> Result<(u16, Vec<u8>), String> {
    let status = response.status().as_u16();
    let mut out = Vec::new();
    response.into_body().into_reader().take(most + 1).read_to_end(&mut out).map_err(|e| e.to_string())?;
    if out.len() as u64 > most {
        return Err("The answer is larger than expected.".into());
    }
    Ok((status, out))
}

impl Transport for Https {
    fn post(&self, url: &str, headers: &[(&str, &str)], body: &[u8], most: u64) -> Result<(u16, Vec<u8>), String> {
        let mut request = self.0.post(url).header("Content-Type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        read(request.send(body).map_err(|e| e.to_string())?, most)
    }

    fn get(&self, url: &str, header: Option<(&str, &str)>, most: u64) -> Result<(u16, Vec<u8>), String> {
        let mut request = self.0.get(url);
        if let Some((name, value)) = header {
            request = request.header(name, value);
        }
        read(request.call().map_err(|e| e.to_string())?, most)
    }
}
