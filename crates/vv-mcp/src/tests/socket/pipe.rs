use super::*;
use crate::{SocketServer, channel, run_headless};
use rmcp::model::{CallToolRequestParams, ClientConfig};
use rmcp::{ClientHandler, ServiceExt};
use vv_session::Session;

#[derive(Clone, Default)]
struct Client;

impl ClientHandler for Client {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::default()
    }
}

/// Not `frametane-mcp-<pid>.sock`: an editor of the user may be looking for those.
fn pipe_path(name: &str) -> PathBuf {
    socket_dir().join(format!("frametane-test-{name}-{}", std::process::id()))
}

async fn wait_for(what: &str, condition: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn clients_connect_through_the_pipe_together_and_are_counted() {
    let (handle, inbox) = channel(|| {});
    let host = std::thread::spawn(move || {
        run_headless(Session::default(), inbox);
    });
    let server = SocketServer::start_at(handle, pipe_path("serve")).unwrap();
    let path = server.path().to_owned();

    let first = Client.serve(connect(&path).await.unwrap()).await.unwrap();
    let second = Client.serve(connect(&path).await.unwrap()).await.unwrap();
    wait_for("the clients are counted", || server.clients() == 2).await;
    for client in [&first, &second] {
        let project = client
            .call_tool(CallToolRequestParams::new("get_project"))
            .await
            .unwrap();
        assert_eq!(project.is_error, Some(false));
    }

    first.cancel().await.unwrap();
    second.cancel().await.unwrap();
    wait_for("the clients are gone", || server.clients() == 0).await;
    drop(server);
    assert!(connect(&path).await.is_err());
    host.join().unwrap();
}

#[tokio::test]
async fn a_second_server_cannot_take_a_pipe_in_use() {
    let path = pipe_path("taken");
    let _listener = PipeListener::bind(&path).unwrap();
    assert!(PipeListener::bind(&path).is_err());
}

#[tokio::test]
async fn the_bridge_forwards_the_last_replies_after_its_input_ends() {
    let path = pipe_path("bridge");
    let mut listener = PipeListener::bind(&path).unwrap();
    let echo = tokio::spawn(async move {
        let mut stream = listener.accept().await.unwrap();
        let mut buf = [0u8; 5];
        stream.read_exact(&mut buf).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        stream.write_all(&buf).await.unwrap();
        // Until the bridge hangs up.
        let _ = stream.read(&mut buf).await;
    });
    let mut out = Vec::new();
    bridge(connect(&path).await.unwrap(), &b"hello"[..], &mut out)
        .await
        .unwrap();
    assert_eq!(out, b"hello");
    echo.await.unwrap();
}

#[test]
fn the_editor_is_chosen_by_pid_or_by_being_the_only_one() {
    let live = [(10, PathBuf::from("a")), (20, PathBuf::from("b"))];
    assert_eq!(choose(&live, Some(20)).unwrap(), PathBuf::from("b"));
    assert_eq!(choose(&live[..1], None).unwrap(), PathBuf::from("a"));
    assert!(
        choose(&live, None)
            .unwrap_err()
            .to_string()
            .contains("10, 20")
    );
    assert!(choose(&[], None).is_err());
    assert!(choose(&live, Some(30)).is_err());
}
