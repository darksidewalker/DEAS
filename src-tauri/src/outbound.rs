//! Requests to an address a person typed (language model, web search). On a server they must not
//! reach the link-local network, where cloud providers answer with the machine's own credentials
//! (project rules §11). The desktop keeps its behaviour.
#[cfg(any(feature = "server", test))]
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// For clients that follow no redirect.
pub fn guard(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    #[cfg(feature = "server")]
    let builder = builder.dns_resolver(std::sync::Arc::new(Resolver));
    builder
}
/// For clients that do follow redirects.
pub fn guard_following(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    #[cfg(feature = "server")]
    let builder = guard(builder).redirect(reqwest::redirect::Policy::custom(|next| {
        if next.previous().len() > 10 || check(next.url()).is_err() {
            next.error("redirect refused")
        } else {
            next.follow()
        }
    }));
    builder
}

/// A number written into the address never passes the resolver.
#[cfg(any(feature = "server", test))]
pub fn check(url: &reqwest::Url) -> Result<(), String> {
    let host = url.host_str().unwrap_or_default();
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(address) if forbidden(address) => {
            Err("This address belongs to the machine's own network services and is refused".into())
        }
        _ => Ok(()),
    }
}

#[cfg(any(feature = "server", test))]
fn forbidden(address: IpAddr) -> bool {
    let v4 = |address: Ipv4Addr| {
        address.is_link_local()
            || address.is_unspecified()
            || address.is_broadcast()
            || address.is_multicast()
            // Alibaba Cloud's metadata service.
            || address == Ipv4Addr::new(100, 100, 100, 200)
    };
    match address {
        IpAddr::V4(address) => v4(address),
        IpAddr::V6(address) => {
            address.to_ipv4().is_some_and(|inner| inner != Ipv4Addr::new(0, 0, 0, 1) && v4(inner))
                || address.is_unspecified()
                || address.is_multicast()
                || address.segments()[0] & 0xffc0 == 0xfe80
                // AWS over IPv6.
                || address == Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254)
        }
    }
}

#[cfg(feature = "server")]
struct Resolver;
#[cfg(feature = "server")]
impl reqwest::dns::Resolve for Resolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let found: Vec<_> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            // One forbidden answer spoils all: a name that mixes them is up to something.
            if found.iter().any(|address| forbidden(address.ip())) {
                return Err("address refused".into());
            }
            Ok(Box::new(found.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_local_and_metadata_addresses_are_refused_and_the_own_network_is_not() {
        let check = |url: &str| check(&reqwest::Url::parse(url).unwrap());
        for bad in [
            "http://169.254.169.254/latest",
            "http://2852039166/",
            "http://[fe80::1]/",
            "http://[::ffff:169.254.169.254]/",
            "http://[fd00:ec2::254]/",
            "http://100.100.100.200/",
            "http://0.0.0.0:11434/",
            "http://[::]/",
        ] {
            assert!(check(bad).is_err(), "{bad}");
        }
        for good in [
            "http://127.0.0.1:11434",
            "http://[::1]:11434",
            "http://nas.lan/",
            "https://api.example.com/v1",
        ] {
            assert!(check(good).is_ok(), "{good}");
        }
    }

    #[cfg(feature = "server")]
    #[tokio::test]
    async fn names_are_checked_after_they_are_resolved() {
        use reqwest::dns::Resolve;
        let ask = |name: &str| Resolver.resolve(name.parse().unwrap());
        assert!(ask("localhost").await.is_ok());
        // Resolved by the system without a network, like any number.
        assert!(ask("169.254.169.254").await.is_err());
    }
}
