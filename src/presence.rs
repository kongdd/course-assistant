//! Issuer view only: relay-only peers may be invisible to `credential peers`.
use crate::{broker::Broker, enrollment::Error};
use rusqlite::Connection;
use serde::Deserialize;
use std::{collections::BTreeMap, net::Ipv4Addr};

#[derive(Deserialize)]
struct Authenticated {
    peer_id: u32,
    ipv4: Option<Ipv4Addr>,
}
#[derive(Deserialize)]
struct Credential {
    credential_id: String,
    peers: Vec<Authenticated>,
}
#[derive(Deserialize)]
struct Credentials {
    credentials: Vec<Credential>,
}
#[derive(Deserialize)]
struct Route {
    id: String,
    ipv4: String,
    cost: String,
}
struct Snapshot {
    auth: Credentials,
    routes: Vec<Route>,
}

impl Snapshot {
    fn read(b: &Broker) -> Option<Self> {
        std::thread::scope(|scope| {
            let peers = scope.spawn(|| b.observe(&["credential", "peers"]));
            let routes = b.observe(&["peer"])?;
            Some(Self {
                auth: serde_json::from_value(peers.join().ok()??).ok()?,
                routes: serde_json::from_value(routes).ok()?,
            })
        })
    }

    fn state(&self, credential: &str, ip: Ipv4Addr) -> &'static str {
        let mut owned = self
            .auth
            .credentials
            .iter()
            .filter(|c| c.credential_id == credential);
        let Some(c) = owned.next() else {
            return "unknown";
        };
        if owned.next().is_some() {
            return "conflict";
        }
        let addr = ip.to_string();
        let mut routes = self.routes.iter().filter(|r| r.ipv4 == addr);
        let route = routes.next();
        let mut others = self
            .auth
            .credentials
            .iter()
            .filter(|other| other.credential_id != credential)
            .flat_map(|other| &other.peers);
        match (c.peers.as_slice(), route) {
            ([], None) => "unseen",
            ([], Some(_)) => "unconfirmed",
            ([p], Some(r))
                if p.ipv4 == Some(ip)
                    && routes.next().is_none()
                    && r.cost == "p2p"
                    && r.id == p.peer_id.to_string()
                    && self.routes.iter().filter(|other| other.id == r.id).count() == 1
                    && !others.any(|o| o.peer_id == p.peer_id || o.ipv4 == Some(ip)) =>
            {
                "verified"
            }
            _ => "conflict",
        }
    }
}

pub fn roster(db: &Connection, broker: &Broker) -> Result<BTreeMap<i64, &'static str>, Error> {
    let mut stmt=db.prepare("SELECT id,credential_id,octet FROM enrollments LEFT JOIN grants ON student=id LEFT JOIN bindings USING(student) LEFT JOIN leases USING(device) WHERE status='approved' AND (phase IS NULL OR phase='active')")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<u8>>(2)?,
        ))
    })?;
    let mut result = BTreeMap::new();
    let snapshot = std::cell::LazyCell::new(|| Snapshot::read(broker));
    for row in rows {
        let (student, cred, octet) = row?;
        let state = match (cred, octet) {
            (Some(key), Some(n)) => snapshot
                .as_ref()
                .map_or("unknown", |s| s.state(&key, Ipv4Addr::new(10, 144, 77, n))),
            _ => "unbound",
        };
        result.insert(student, state);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn presence_requires_one_authenticated_peer_and_one_matching_route() {
        let ip = Ipv4Addr::new(10, 144, 77, 3);
        let peer = json!({"peer_id":7,"ipv4":"10.144.77.3"});
        let route = json!({"id":"7","ipv4":"10.144.77.3","cost":"p2p"});
        let state = |peers, other, routes| {
            Snapshot{
            auth:serde_json::from_value(json!({"credentials":[{"credential_id":"a","peers":peers},{"credential_id":"b","peers":other}]})).unwrap(),
            routes:serde_json::from_value(routes).unwrap(),
        }.state("a",ip)
        };
        assert_eq!(state(json!([peer]), json!([]), json!([route])), "verified");
        assert_eq!(state(json!([]), json!([]), json!([])), "unseen");
        assert_eq!(
            state(json!([]), json!([peer]), json!([route])),
            "unconfirmed"
        );
        for (owned, other, routes) in [
            (json!([peer, peer]), json!([]), json!([route])),
            (json!([peer]), json!([peer]), json!([route])),
            (json!([peer]), json!([]), json!([route, route])),
            (
                json!([peer]),
                json!([]),
                json!([{"id":"8","ipv4":"10.144.77.3","cost":"p2p"}]),
            ),
            (
                json!([peer]),
                json!([]),
                json!([{"id":"7","ipv4":"10.144.77.3","cost":"relay(2)"}]),
            ),
        ] {
            assert_ne!(state(owned, other, routes), "verified");
        }
    }
}
