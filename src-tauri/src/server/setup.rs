//! Where the server listens and which address the browser uses. An unsafe setup does not start.
use std::net::SocketAddr;

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8791";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    pub listen: Option<String>,
    /// The exact address in the browser, e.g. `https://deas.example.com`.
    pub public_origin: Option<String>,
    /// The operator states that an HTTPS reverse proxy stands in front.
    pub behind_proxy: bool,
    pub tls: bool,
}

/// How requests are recognised as meant for this server.
#[derive(Clone, Debug, PartialEq)]
pub enum Site {
    /// Plain HTTP on this machine only, also through an SSH tunnel with another port.
    Loopback,
    /// HTTPS, ended here or at the declared proxy.
    Public { origin: String, host: String },
}

fn loopback_name(host: &str) -> bool {
    let (name, port) = match host.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((name, port)) => (name, port.strip_prefix(':')),
            None => return false,
        },
        None => match host.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (host, None),
        },
    };
    port.is_none_or(|port| port.parse::<u16>().is_ok())
        && (name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1" || name == "::1")
}

impl Site {
    pub fn secure(&self) -> bool {
        matches!(self, Self::Public { .. })
    }
    pub fn host_allowed(&self, host: &str) -> bool {
        match self {
            Self::Loopback => loopback_name(host),
            Self::Public { host: own, .. } => {
                own.eq_ignore_ascii_case(host.strip_suffix(":443").unwrap_or(host))
            }
        }
    }
    /// Exactly this site: another port of the same machine is another site.
    pub fn origin_allowed(&self, origin: &str, host: &str) -> bool {
        match self {
            Self::Loopback => {
                self.host_allowed(host) && origin.eq_ignore_ascii_case(&format!("http://{host}"))
            }
            Self::Public { origin: own, .. } => own == origin,
        }
    }
}

pub fn check(options: &Options) -> Result<(SocketAddr, Site), String> {
    let listen = options.listen.as_deref().unwrap_or(DEFAULT_LISTEN);
    let address: SocketAddr = listen
        .parse()
        .map_err(|_| format!("--listen needs an IP address and a port, like {DEFAULT_LISTEN}"))?;
    if options.tls && options.behind_proxy {
        return Err("Choose --tls-cert/--tls-key or --behind-proxy, not both".into());
    }
    let Some(origin) = &options.public_origin else {
        if options.tls || options.behind_proxy {
            return Err("HTTPS needs --public-origin, the exact address in the browser".into());
        }
        if !address.ip().is_loopback() {
            return Err(format!(
                "{address} can be reached from other machines, and without HTTPS the password could be read on the way. Add --public-origin with either --tls-cert and --tls-key or --behind-proxy, or listen on 127.0.0.1 and use an SSH tunnel"
            ));
        }
        return Ok((address, Site::Loopback));
    };
    let url = reqwest::Url::parse(origin).map_err(|_| "--public-origin is not a valid address")?;
    if url.scheme() != "https" || url.origin().ascii_serialization() != *origin {
        return Err(
            "--public-origin must be https:// with the host name only, like https://deas.example.com"
                .into(),
        );
    }
    if !options.tls && !options.behind_proxy {
        return Err(
            "--public-origin needs HTTPS: add --tls-cert and --tls-key, or --behind-proxy".into(),
        );
    }
    let host = origin["https://".len()..].to_owned();
    Ok((
        address,
        Site::Public {
            origin: origin.clone(),
            host,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(listen: &str, origin: Option<&str>, tls: bool, proxy: bool) -> Options {
        Options {
            listen: Some(listen.into()),
            public_origin: origin.map(Into::into),
            behind_proxy: proxy,
            tls,
        }
    }

    #[test]
    fn unsafe_setups_do_not_start() {
        const O: Option<&str> = Some("https://deas.example.com");
        for bad in [
            options("0.0.0.0:8791", None, false, false),
            options("192.0.2.10:8791", None, false, false),
            options("[::]:8791", None, false, false),
            options("0.0.0.0:8791", O, false, false),
            options("127.0.0.1:8791", O, false, false),
            options("0.0.0.0:8791", None, true, false),
            options("0.0.0.0:8791", None, false, true),
            options("0.0.0.0:8791", O, true, true),
            options("0.0.0.0:8791", Some("http://deas.example.com"), false, true),
            options(
                "0.0.0.0:8791",
                Some("https://deas.example.com/"),
                false,
                true,
            ),
            options(
                "0.0.0.0:8791",
                Some("https://a@deas.example.com"),
                false,
                true,
            ),
            options("0.0.0.0:8791", Some("*"), false, true),
            options("localhost", None, false, false),
        ] {
            assert!(check(&bad).is_err(), "{bad:?}");
        }
        assert_eq!(check(&Options::default()).unwrap().1, Site::Loopback);
        assert!(check(&options("0.0.0.0:8791", O, true, false))
            .unwrap()
            .1
            .secure());
        assert!(check(&options("0.0.0.0:8791", O, false, true))
            .unwrap()
            .1
            .secure());
    }

    #[test]
    fn only_the_own_host_and_origin_count() {
        let local = Site::Loopback;
        for host in [
            "127.0.0.1:8791",
            "localhost:9000",
            "[::1]:8791",
            "localhost",
        ] {
            assert!(local.host_allowed(host), "{host}");
            assert!(local.origin_allowed(&format!("http://{host}"), host));
        }
        for host in [
            "",
            "evil.example",
            "localhost.evil.example",
            "127.0.0.1.evil.example:80",
            "localhost:x",
            "[::1",
        ] {
            assert!(!local.host_allowed(host), "{host}");
            assert!(!local.origin_allowed(&format!("http://{host}"), host));
        }
        assert!(!local.origin_allowed("http://localhost:3000", "localhost:8791"));
        assert!(!local.origin_allowed("null", "localhost:8791"));

        let public = check(&options(
            "127.0.0.1:1",
            Some("https://deas.example.com"),
            false,
            true,
        ))
        .unwrap()
        .1;
        assert!(
            public.host_allowed("deas.example.com") && public.host_allowed("DEAS.example.com:443")
        );
        assert!(
            !public.host_allowed("localhost:8791") && !public.host_allowed("deas.example.com:8443")
        );
        for origin in [
            "http://deas.example.com",
            "https://evil.example",
            "https://deas.example.com.evil.example",
            "null",
            "",
        ] {
            assert!(
                !public.origin_allowed(origin, "deas.example.com"),
                "{origin}"
            );
        }
    }
}
