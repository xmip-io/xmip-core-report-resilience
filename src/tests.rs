use configure::fixture::test_cluster;

use super::*;
use report::fixture::{Composed, LOCATIONS};
use report::{Probe, State};

fn row<'r>(rows: &'r [Line<'_>], name: &str) -> &'r Line<'r> {
    rows.iter()
        .find(|held| held.name == name)
        .unwrap_or_else(|| panic!("no row '{name}'"))
}

/// The Reference Environment: a row per role, evidence of the configured
/// witness and two durable copies, its standby's lag where it is
/// seen, work one node alone may take a gap, and a Send Port failing over
/// to a second Send Location losing nothing.
#[test]
fn the_reference_environment_shows_each_part_and_its_single_points() {
    let cluster = test_cluster();
    let rows = rows(&cluster.text).expect("reads");
    let given = redundancy::of(&cluster.text).expect("reads");
    assert_eq!(rows.len(), given.roles.len() + 2 + given.work.len());
    for (role, nodes) in &given.roles {
        let found = row(&rows, &format!("The {} role", role.name()));
        let state = if nodes.len() > 1 {
            State::Evidence
        } else {
            State::Gap
        };
        assert_eq!(found.state, state.words(), "{}", found.says);
        assert_eq!(found.detail, nodes.join(", "));
    }
    let storage = row(&rows, "Xmip Storage");
    assert_eq!(storage.state, State::Evidence.words());
    let witness = given.storage.witness.as_ref().expect("configured witness");
    assert!(storage.says.contains(witness.address.as_str()));
    let (primary, _) = given
        .storage
        .nodes
        .iter()
        .find(|(_, place)| *place == 0)
        .expect("the first listed is a node of the file");
    assert!(
        storage.says.starts_with(primary.as_str()),
        "{}",
        storage.says
    );
    let lag = row(&rows, "Standby lag");
    assert_eq!(lag.state, State::Evidence.words());
    assert!(
        lag.says.contains(&format!("{primary}/storage")),
        "{}",
        lag.says
    );
    for work in &given.work {
        let name = format!(
            "{} '{}' of '{}'",
            work.placed.said(),
            work.name,
            work.application
        );
        let found = row(&rows, &name);
        if work.able.len() < 2 {
            assert_eq!(found.state, State::Gap.words(), "{name}: {}", found.says);
            assert!(found.says.contains("is able to take it"), "{}", found.says);
        }
    }
    let failing_over = given
        .sends
        .iter()
        .find(|send| send.leaves_by.len() > 1 && send.failover == Some(Failover::Next))
        .expect("the Reference Environment fails one over");
    let found = row(
        &rows,
        &format!(
            "Send Port '{}' of '{}'",
            failing_over.name, failing_over.application
        ),
    );
    assert!(found.says.contains("losing nothing"), "{}", found.says);
    let one = given
        .sends
        .iter()
        .find(|send| send.leaves_by.len() == 1)
        .expect("one leaving by one");
    let found = row(
        &rows,
        &format!("Send Port '{}' of '{}'", one.name, one.application),
    );
    assert_eq!(found.state, State::Gap.words());
    assert!(found.says.contains("the Message fails"), "{}", found.says);
}

#[test]
fn the_database_administrator_controls_server_failover() {
    let cluster = test_cluster();
    let source = format!(
        "[service]\nname = \"orders\"\ncluster_name = \"{}\"\n[nodes.{}]\nroles = \"storage\"\n",
        cluster.name,
        cluster.node(0).name
    );
    let whole =
        Composed::cluster(&source, Vec::new()).kept("runtime", report::AtRest::Server("mssql"));
    let full = REPORT
        .open(&whole, None, Some("Xmip Storage"))
        .expect("report");
    let says = full["full"]["says"].as_str().expect("finding");
    assert!(says.contains("database administrator"));
    assert!(!says.contains("witness"));
}

#[test]
fn an_unwitnessed_pair_has_only_planned_handover() {
    let cluster = test_cluster();
    let [one, two] = [0, 1].map(|place| cluster.node(place).name.clone());
    let source = format!(
        "[storage]\nnodes = [\"{one}:1\", \"{two}:2\"]\n\
         [nodes.{one}]\nroles = \"storage\"\n[nodes.{two}]\nroles = \"storage\"\n"
    );
    let report = rows(&source).expect("planned handover");
    let storage = row(&report, "Xmip Storage");
    assert_eq!(storage.state, State::Gap.words());
    assert!(storage.says.contains("planned handover"));
    assert!(!report.iter().any(|entry| entry.name == "The witness role"));
}

/// One node to each role and one Storage node: every role a gap, Xmip
/// Storage a gap closed by listing a second, and no standby to lag.
#[test]
fn a_part_only_one_of_which_stands_is_a_gap() {
    let cluster = test_cluster();
    let [one, two] = [0, 1].map(|place| cluster.node(place).name.clone());
    let text = format!(
        "[storage]\nnodes = [\"{two}:7443\"]\n\
         [nodes.{one}]\nroles = \"receiving\"\n[nodes.{two}]\nroles = \"storage\"\n"
    );
    let rows = rows(&text).expect("reads");
    let receiving = row(&rows, "The receiving role");
    assert_eq!(receiving.state, State::Gap.words());
    assert!(receiving.says.starts_with(&format!("Only {one}")));
    let storage = row(&rows, "Xmip Storage");
    assert_eq!(storage.state, State::Gap.words());
    assert!(
        storage.says.contains(&format!("one node, {two}")),
        "{}",
        storage.says
    );
    assert!(matches!(
        storage.actions.as_slice(),
        [Action::Configure { setting, .. }] if setting == "storage.nodes"
    ));
    assert_eq!(
        row(&rows, "Standby lag").state,
        State::NotApplicable.words()
    );
}

/// Opened, it answers as every opened Report does: the cluster named in
/// its title, a tally of every state, a row per part and one part in
/// full; a node's own document it refuses, naming the cluster's file.
#[test]
fn opened_it_answers_the_one_shape_on_the_cluster_s_file() {
    let cluster = test_cluster();
    let whole = Composed::cluster(&cluster.text, Vec::new());
    let answer = REPORT.open(&whole, None, None).expect("opens");
    assert!(
        answer["title"]
            .as_str()
            .is_some_and(|title| title.contains(&cluster.name)),
        "{answer}"
    );
    assert_eq!(answer["detail"], "nodes");
    let counted: u64 = answer["tally"]
        .as_array()
        .expect("a tally")
        .iter()
        .filter_map(|state| state["count"].as_u64())
        .sum();
    let rows = answer["rows"].as_array().expect("rows");
    assert_eq!(usize::try_from(counted), Ok(rows.len()));
    let full = REPORT
        .open(&whole, None, Some("Xmip Storage"))
        .expect("opens a row");
    assert_eq!(full["full"]["state"], State::Evidence.words());
    assert!(
        full["full"]["says"]
            .as_str()
            .is_some_and(|s| s.contains("Witness"))
    );
    let refused = REPORT
        .open(&Composed::of(LOCATIONS), None, None)
        .expect_err("a node's own document");
    assert!(refused.contains("cluster.xmip"), "{refused}");
    let unknown = REPORT
        .open(&whole, None, Some("no such part"))
        .expect_err("no such part");
    assert!(unknown.contains("Xmip Storage"), "{unknown}");
}
