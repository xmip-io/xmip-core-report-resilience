#![forbid(unsafe_code)]
//! The Resilience Report (ADR-0072, amendments 2026-11-12 and 2026-12-09),
//! which takes in what *Redundancy* and *Fail Over* were named for: every
//! single point of failure a cluster's file gives, each standby's lag
//! behind its primary, and what a failover would lose. A row per role,
//! one for Xmip Storage, one for its standbys' lag and one per piece of
//! work, each a gap where one node, or none, stands, with the action that
//! closes it.
//!
//! It presents what `configure::redundancy` reads, the one reading of how
//! many of each part the file gives, and the rules ADR-0056 records: a
//! Receive Location and a Send Port run on one node and a Work Process on
//! every node able to; a primary Storage node stopped in order hands over
//! to a ready standby, and a witnessed pair requires both copies
//! before acknowledging writes. A standby's lag is
//! measured by the running primary, so the file says where it is seen.
//!
//! A module of its own, `xmip-core-report-resilience`, answering through the
//! shared opening of `xmip-core-report` (the owner, 2026-12-09: *Prefer
//! repos, modules instead of baking things into an existing module or
//! repo where functionality, enums or objects does not belong*);
//! xmip-core-operate carries it into the runtime's list.

use configure::placed::Placed;
use configure::port::Failover;
use configure::redundancy::{self, Redundancy, Send, Storage, Work};
use xcore::settings::Applies;

use report::whole::Whole;
use report::{Action, Behind, Finding, Line};

/// The Report's name, as it is listed and opened by.
pub const NAME: &str = "Resilience";

/// What it covers, in a sentence.
pub const COVERS: &str = "Configured single points of failure, what a failover could lose, \
                          and where to check live standby lag.";

/// The Resilience Report, as it is opened: a row per part, its detail the
/// nodes the part is on.
pub const REPORT: Whole = Whole {
    name: NAME,
    row: "part",
    detail: "nodes",
    levels: &[
        "the cluster, with a tally of its parts by state",
        "a row per part: each role, Xmip Storage, its standbys' lag and each piece of work, \
         with the nodes it is on",
        "one part: what stands while a node is gone, what a failover would lose, and the \
         actions that close a gap",
    ],
    titled: |cluster| format!("What stands while a node of cluster {cluster} is gone"),
    lines: |cluster, installation| {
        let server = match installation.at_rest("runtime") {
            report::AtRest::Server(name) => Some(name),
            _ => None,
        };
        configured(cluster, server)
    },
};

/// The record the rules it presents are Xmip's own in.
const RECORD: &str = "ADR-0056";

/// Every part of the cluster's file `cluster`: its roles, Xmip Storage,
/// its standbys' lag, then each piece of work, in the file's order.
///
/// # Errors
/// Where the file does not read as a cluster's.
pub fn rows(cluster: &str) -> Result<Vec<Line<'static>>, String> {
    configured(cluster, None)
}

fn configured(cluster: &str, server: Option<&str>) -> Result<Vec<Line<'static>>, String> {
    let given = redundancy::of(cluster)?;
    let mut rows = roles(&given);
    if let Some(name) = server {
        rows.extend(database::rows(name));
    } else {
        rows.extend(storage(&given.storage));
    }
    rows.extend(given.work.iter().map(|work| worked(work, &given)));
    Ok(rows)
}

/// A row per role: a gap where one node declares it, or none.
fn roles(given: &Redundancy) -> Vec<Line<'static>> {
    given
        .roles
        .iter()
        .map(|(role, nodes)| {
            let (name, meaning) = (role.name(), role.meaning());
            let behind = nodes
                .iter()
                .map(|node| Behind::setting(format!("nodes.{node}.roles"), name))
                .collect();
            if name == "witness" {
                return Line::found(
                    "The witness role",
                    listed(nodes),
                    Finding::gap(
                        "The witness grants one writer. If grants expire, writes pause.",
                        behind,
                        vec![Action::outside(
                            "Protect the independent witness and its grant database.",
                        )],
                    ),
                );
            }
            let declare = || {
                vec![Action::configure(
                    "nodes.<node>.roles",
                    format!("declare '{name}' on a second node"),
                )]
            };
            let finding = match nodes.as_slice() {
                [] => Finding::gap(
                    format!(
                        "No node declares the {name} role, which the cluster's work needs: no \
                         node {meaning}."
                    ),
                    behind,
                    declare(),
                ),
                [one] => Finding::gap(
                    format!(
                        "Only {one} declares the {name} role: while it is gone, no node \
                         {meaning}."
                    ),
                    behind,
                    declare(),
                ),
                _ => Finding::evidence(
                    format!(
                        "{} nodes declare the {name} role: while one is gone, the others \
                         still {meaning}.",
                        nodes.len()
                    ),
                    behind,
                ),
            };
            Line::found(format!("The {name} role"), listed(nodes), finding)
        })
        .collect()
}

/// Xmip Storage's row, and its standbys' lag.
fn storage(storage: &Storage) -> [Line<'static>; 2] {
    let behind = vec![
        Behind::setting("storage.nodes", storage.listed.join(", ")),
        Behind::Record(RECORD),
    ];
    let list = || {
        Action::configure(
            "storage.nodes",
            "review local ownership and outage tolerance with the database administrator",
        )
    };
    // Each entry by its node's name where it names a node of the file.
    let nodes: Vec<String> = (0_u32..)
        .zip(&storage.listed)
        .map(|(place, entry)| {
            let node = storage.nodes.iter().find(|(_, at)| *at == place);
            node.map_or_else(|| entry.clone(), |(node, _)| node.clone())
        })
        .collect();
    let (finding, lag) = match nodes.as_slice() {
        [] => (
            Finding::gap(
                "[storage] nodes lists no Storage node: a node declaring the storage role \
                 keeps its own data alone, and no other node starts.",
                behind.clone(),
                vec![list()],
            ),
            Finding::not_applicable("Xmip Storage has no standby to lag.", behind),
        ),
        [one] => (
            Finding::gap(
                format!(
                    "Xmip Storage has one node, {one}: while it is gone, no node stores \
                     anything, and what it holds is on it alone."
                ),
                behind.clone(),
                vec![list()],
            ),
            Finding::not_applicable("Xmip Storage has no standby to lag.", behind),
        ),
        [primary, standby] => {
            let finding = if let Some(witness) = &storage.witness {
                let address = &witness.address;
                let set = witness.set;
                let mut facts = behind.clone();
                facts.push(Behind::setting(
                    "storage.witness.address",
                    address.to_string(),
                ));
                facts.push(Behind::setting("storage.witness.set", set.to_string()));
                Finding::evidence(
                    format!(
                        "{primary} and {standby} must both persist writes. Witness {address} \
                        grants one writer for set {set}. After a primary failure the standby \
                        can take over once the previous grant expires. Writes wait for both copies."
                    ),
                    facts,
                )
            } else {
                Finding::gap(
                    "This embedded pair uses planned handover. If the primary disappears, \
                     writes wait for it to return. Asynchronous changes can be lost.",
                    behind.clone(),
                    vec![Action::outside(
                        "Ask the database administrator whether to enable \
                        an independent witness for automatic takeover.",
                    )],
                )
            };
            (
                finding,
                Finding::evidence(
                    format!(
                        "Check live replication lag on {primary}/storage while {primary} leads."
                    ),
                    behind,
                ),
            )
        }
        [primary, standbys @ ..] => (
            Finding::gap(
                format!(
                    "{primary} is the first primary and {} its standby, each copying the \
                     primary's writes in order, asynchronously. A primary stopped in order \
                     hands over to a ready standby and loses nothing; one killed or cut off \
                     is waited for, never replaced, in this configuration (open problem \
                     45), and loses the writes it had not handed on.",
                    standbys.join(", ")
                ),
                behind.clone(),
                vec![Action::outside(
                    "Stop a Storage node in order, never by killing it, and bring a primary \
                     that is gone back: until every Storage node listed answers, a node that \
                     cannot reach it stores nothing.",
                )],
            ),
            Finding::evidence(
                format!(
                    "The primary measures each standby's lag behind it as the cluster runs, \
                     and every surface shows it in the primary's storage record, {primary}/storage \
                     while {primary} is the primary: the cluster's file holds none."
                ),
                behind,
            ),
        ),
    };
    [
        Line::found("Xmip Storage", listed(&nodes), finding),
        Line::found("Standby lag", listed(&nodes), lag),
    ]
}

/// One piece of work's row: a gap where one node is able to take it, or
/// none, and, for a Send Port, where a Message fails once its Send Location
/// has failed its retries.
fn worked(work: &Work, given: &Redundancy) -> Line<'static> {
    let mut says = Vec::new();
    let mut actions = Vec::new();
    let mut behind = Vec::new();
    if work.placed == Placed::Receive {
        behind.push(Behind::location(Applies::Receive, work.name.clone()));
    }
    if !work.requires.is_empty() {
        behind.push(Behind::setting("requires", work.requires.join(", ")));
    }
    let capability = || {
        if work.requires.is_empty() {
            Action::configure(
                "nodes.<node>.roles",
                format!("declare '{}' on a second node", work.role.name()),
            )
        } else {
            Action::configure(
                "nodes.<node>.capabilities",
                format!(
                    "declare {} on a second node serving its stage",
                    work.requires.join(", ")
                ),
            )
        }
    };
    let others: Vec<String> = work
        .able
        .iter()
        .filter(|node| !work.runs_on.contains(node))
        .cloned()
        .collect();
    match (work.able.as_slice(), work.placed) {
        ([], _) => {
            says.push("No node is able to take it, so it does not run.".to_string());
            actions.push(capability());
        }
        ([one], _) => {
            says.push(format!(
                "Only {one} is able to take it: while {one} is gone, it stops."
            ));
            actions.push(capability());
        }
        (_, Placed::Process) => says.push(format!(
            "It runs on {}, which share its turns: while one is gone, the others take them.",
            listed(&work.runs_on)
        )),
        _ => says.push(format!(
            "It runs on {}; {} can take it too, so the cluster's nodes placed again move it \
             off a node that is gone.",
            listed(&work.runs_on),
            listed(&others)
        )),
    }
    if work.placed == Placed::Send
        && let Some(send) = given
            .sends
            .iter()
            .find(|send| send.application == work.application && send.name == work.name)
    {
        sending(send, (&mut says, &mut actions, &mut behind));
    }
    let says = says.join(" ");
    let finding = if actions.is_empty() {
        Finding::evidence(says, behind)
    } else {
        Finding::gap(says, behind, actions)
    };
    let name = format!(
        "{} '{}' of '{}'",
        work.placed.said(),
        work.name,
        work.application
    );
    Line::found(name, listed(&work.runs_on), finding)
}

/// What a failover of the Send Port `send` would lose, said into `found`.
fn sending(
    send: &Send,
    found: (
        &mut Vec<String>,
        &mut Vec<Action<'static>>,
        &mut Vec<Behind<'static>>,
    ),
) {
    let (says, actions, behind) = found;
    behind.extend(
        send.leaves_by
            .iter()
            .map(|location| Behind::location(Applies::Send, location.clone())),
    );
    let tried = send.retry.as_ref().map_or_else(String::new, |retry| {
        format!(" ({} tries, {} apart)", retry.attempts, retry.backoff)
    });
    let Some(first) = send.leaves_by.first() else {
        return;
    };
    let fails = format!("once '{first}' has failed its retries{tried}, the Message fails");
    match (send.leaves_by.get(1), send.failover) {
        (Some(next), Some(Failover::Next)) => says.push(format!(
            "It fails over from '{first}' to '{next}' once '{first}' has failed its \
             retries{tried}, losing nothing."
        )),
        (Some(_), _) => {
            says.push(format!(
                "It names {} Send Locations and no failover: {fails}.",
                send.leaves_by.len()
            ));
            actions.push(Action::configure("failover", "\"next\""));
        }
        (None, _) => {
            says.push(format!("It leaves by one Send Location: {fails}."));
            actions.push(Action::configure(
                "send_locations",
                format!("name a second Send Location after '{first}', with failover = \"next\""),
            ));
        }
    }
}

/// `nodes` in a few words: `RX1, RX2`, or `none`.
fn listed(nodes: &[String]) -> String {
    if nodes.is_empty() {
        "none".to_string()
    } else {
        nodes.join(", ")
    }
}

mod database;

#[cfg(test)]
mod tests;
