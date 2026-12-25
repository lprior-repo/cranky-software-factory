//! R8: a retried command takes effect once, across lost replies and restarts.

use csf_kit::{
    node::{Canary, Node, Request},
    storage::SimDisk,
};
use holds_app::Holds;
use holds_core::Account;

#[test]
fn a_retry_after_a_restart_takes_effect_once() -> Result<(), String> {
    let genesis = Account::open(10);
    let reserve = Request {
        client: 1,
        seq: 1,
        cmd: vec![0, 4],
    };

    let mut node = Node::<Holds, _>::open(SimDisk::default(), &genesis, Canary::None)
        .map_err(|e| e.to_string())?;
    let first = node.handle(&reserve).map_err(|e| e.to_string())?;
    assert!(first.is_some());
    assert_eq!(node.state().available(), 6);

    let mut reopened = Node::<Holds, _>::open(node.into_storage(), &genesis, Canary::None)
        .map_err(|e| e.to_string())?;
    let retried = reopened.handle(&reserve).map_err(|e| e.to_string())?;
    assert_eq!(retried, first);
    assert_eq!(reopened.state().available(), 6);
    assert_eq!(reopened.state().pending(), 4);
    Ok(())
}
