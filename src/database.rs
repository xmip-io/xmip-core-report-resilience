//! A database endpoint does not reveal the membership of its failover cluster.
use report::{Action, Behind, Finding, Line};

pub(super) fn rows(server: &str) -> [Line<'static>; 2] {
    let facts = vec![Behind::setting("runtime.storage", server.to_owned())];
    let policy = Finding::gap(
        format!(
            "The {server} database administrator controls replication and failover. \
            Xmip cannot infer database copies or quorum from the number of Xmip nodes. \
            Server database adapters remain under development."
        ),
        facts.clone(),
        vec![Action::outside(
            "Verify the database endpoint, recovery policy and reconnection after failover.",
        )],
    );
    let lag = Finding::not_applicable(
        "Use the database provider's replication and availability metrics.",
        facts,
    );
    [
        Line::found("Xmip Storage", server.to_owned(), policy),
        Line::found("Standby lag", server.to_owned(), lag),
    ]
}
