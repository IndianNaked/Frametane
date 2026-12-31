use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc;
use std::time::Duration;

use super::*;

const WAIT: Duration = Duration::from_secs(10);

#[test]
fn keys_come_in_and_states_go_out() {
    let path = socket_dir().join(format!("frametane-test-deck-{}", std::process::id()));
    let (sender, received) = mpsc::channel();
    let server = DeckServer::start_at(
        path.clone(),
        Arc::new(move |message| sender.send(message).unwrap()),
    )
    .unwrap();
    server.publish("one".into());

    let pipe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    let mut states = BufReader::new(pipe.try_clone().unwrap()).lines();
    assert_eq!(states.next().unwrap().unwrap(), "one", "on arrival");
    server.publish("one".into());
    server.publish("two".into());
    assert_eq!(states.next().unwrap().unwrap(), "two", "only changes");

    (&pipe).write_all(b"{\"down\":\"split\"}\n{\"up\"").unwrap();
    (&pipe).write_all(b":\"split\"}\n").unwrap();
    for line in ["{\"down\":\"split\"}", "{\"up\":\"split\"}"] {
        assert_eq!(
            received.recv_timeout(WAIT).unwrap(),
            FromDeck::Line(line.into())
        );
    }
    drop((states, pipe));
    assert_eq!(received.recv_timeout(WAIT).unwrap(), FromDeck::Left);
}

#[test]
fn a_client_that_never_ends_its_line_is_dropped() {
    let path = socket_dir().join(format!("frametane-test-long-{}", std::process::id()));
    let (sender, received) = mpsc::channel();
    let _server = DeckServer::start_at(
        path.clone(),
        Arc::new(move |message| sender.send(message).unwrap()),
    )
    .unwrap();
    let mut pipe = std::fs::OpenOptions::new().write(true).open(&path);
    let _ = pipe.as_mut().unwrap().write_all(&[b'x'; 3 * LONGEST_LINE]);
    assert_eq!(received.recv_timeout(WAIT).unwrap(), FromDeck::Left);
}
