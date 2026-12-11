#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! The attachment tools of the MCP bridge against a scripted transport: what
//! each sends, and the shape in which `read_attachment`'s text reaches a
//! client.

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};

use yagura_daemon::mcp::attachment_tools::{delete_attachment, read_attachment, write_attachment};
use yagura_daemon::mcp::server::YaguraMcpServer;
use yagura_daemon::mcp::tools::send_handoff;
use yagura_protocol::{ClientMessage, DaemonMessage, DeliveryState};

use super::report_tools::{MockTransport, assert_refused_locally, daemon_error};
use super::tool_listing::{recv_response, send_line};

const ID: &str = "a-0123456789abcdef0123456789abcdef";

fn args<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("tool arguments must deserialize")
}

fn part(text: &str, offset: u64, next_offset: Option<u64>, total_bytes: u64) -> DaemonMessage {
    DaemonMessage::AttachmentRead {
        offset,
        next_offset,
        total_bytes,
        text: text.to_string(),
    }
}

/// What a client receives from one `tools/call` of `read_attachment`.
async fn call_through_the_server(transport: MockTransport, arguments: Value) -> Value {
    let (client, server_end) = tokio::io::duplex(1 << 20);
    let server = YaguraMcpServer::new(transport);
    tokio::spawn(async move {
        if let Ok(running) = rmcp::serve_server(server, server_end).await {
            let _ = running.waiting().await;
        }
    });
    let (read, mut write) = tokio::io::split(client);
    let mut lines = BufReader::new(read).lines();
    send_line(
        &mut write,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" }
            }
        }),
    )
    .await;
    recv_response(&mut lines, 1).await;
    send_line(
        &mut write,
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await;
    send_line(
        &mut write,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "read_attachment", "arguments": arguments },
        }),
    )
    .await;
    recv_response(&mut lines, 2).await["result"].clone()
}

#[tokio::test]
async fn read_attachment_delivers_one_header_line_and_then_the_text_as_written() {
    let text = "{\"not\":\"a header\"}\n\ttabbed \\ backslash\n日本語\n";
    let cases = [
        (
            Some(40),
            "{\"next_offset\":40,\"offset\":3,\"total_bytes\":90}\n",
        ),
        (
            None,
            "{\"next_offset\":null,\"offset\":3,\"total_bytes\":90}\n",
        ),
    ];

    for (next_offset, header) in cases {
        let transport = MockTransport::with_response(Ok(part(text, 3, next_offset, 90)));

        let result =
            call_through_the_server(transport, json!({ "attachment_id": ID, "offset": 3 })).await;

        assert_eq!(result["isError"], json!(false), "{result}");
        assert_eq!(
            result["content"],
            json!([{ "type": "text", "text": format!("{header}{text}") }]),
        );
    }
}

#[tokio::test]
async fn the_attachment_tools_send_what_they_were_given() {
    let transport = MockTransport::with_response(Ok(DaemonMessage::AttachmentWritten {
        attachment_id: ID.to_string(),
        total_bytes: 6,
    }));
    let written = write_attachment(&transport, args(json!({ "text": "a\r\nb\rc\r\n" })))
        .await
        .expect("write_attachment");
    assert_eq!(written, json!({ "attachment_id": ID, "total_bytes": 6 }));
    assert_eq!(
        transport.last_sent(),
        ClientMessage::WriteAttachment {
            text: "a\nb\nc\n".to_string(),
            append_to: None,
        },
        "line endings are normalized before the daemon counts and keeps the text"
    );

    let transport = MockTransport::with_response(Ok(DaemonMessage::AttachmentWritten {
        attachment_id: ID.to_string(),
        total_bytes: 12,
    }));
    let appended = write_attachment(
        &transport,
        args(json!({ "text": "more\r\n", "append_to": ID })),
    )
    .await
    .expect("write_attachment");
    assert_eq!(appended, json!({ "attachment_id": ID, "total_bytes": 12 }));
    assert_eq!(
        transport.last_sent(),
        ClientMessage::WriteAttachment {
            text: "more\n".to_string(),
            append_to: Some(ID.to_string()),
        }
    );

    let transport = MockTransport::with_response(Ok(part("x", 7, None, 8)));
    read_attachment(
        &transport,
        args(json!({ "attachment_id": ID, "offset": 7, "length": 100 })),
    )
    .await
    .expect("read_attachment");
    assert_eq!(
        transport.last_sent(),
        ClientMessage::ReadAttachment {
            attachment_id: ID.to_string(),
            offset: Some(7),
            length: Some(100),
        }
    );

    let transport = MockTransport::with_response(Ok(DaemonMessage::AttachmentDeleted {
        attachment_id: ID.to_string(),
    }));
    let deleted = delete_attachment(&transport, args(json!({ "attachment_id": ID })))
        .await
        .expect("delete_attachment");
    assert_eq!(deleted, json!({ "attachment_id": ID }));
    assert_eq!(
        transport.last_sent(),
        ClientMessage::DeleteAttachment {
            attachment_id: ID.to_string()
        }
    );

    let transport = MockTransport::with_response(Ok(DaemonMessage::HandoffSent {
        window_id: "w-1".to_string(),
        opened: false,
        id: "envelope-1".to_string(),
        state: DeliveryState::Queued,
        note: None,
        name: None,
    }));
    send_handoff(
        &transport,
        args(json!({
            "window_id": "w-1",
            "reference": "the review",
            "note": "read it",
            "attachment_id": ID,
        })),
    )
    .await
    .expect("send_handoff");
    assert!(
        matches!(
            transport.last_sent(),
            ClientMessage::SendHandoff { attachment_id: Some(ref sent), .. } if sent == ID
        ),
        "{:?}",
        transport.last_sent()
    );
}

#[tokio::test]
async fn the_attachment_tools_refuse_a_missing_argument_before_any_round_trip() {
    for value in [json!({}), json!({ "text": "" })] {
        let transport = MockTransport::never_called();
        let result = write_attachment(&transport, args(value.clone())).await;
        assert_refused_locally(result, &transport, &format!("write {value}"));
    }
    for value in [json!({}), json!({ "attachment_id": "" })] {
        let transport = MockTransport::never_called();
        let result = read_attachment(&transport, args(value.clone()))
            .await
            .map(Value::String);
        assert_refused_locally(result, &transport, &format!("read {value}"));

        let transport = MockTransport::never_called();
        let result = delete_attachment(&transport, args(value.clone())).await;
        assert_refused_locally(result, &transport, &format!("delete {value}"));
    }
}

#[tokio::test]
async fn an_unreadable_attachment_keeps_the_daemons_code() {
    let refusal = || Ok(daemon_error("attachment_not_found", "no such attachment"));

    let transport = MockTransport::with_response(refusal());
    let err = read_attachment(&transport, args(json!({ "attachment_id": ID })))
        .await
        .expect_err("the daemon refused");
    assert_eq!(err.code(), "attachment_not_found", "{err:?}");

    let transport = MockTransport::with_response(refusal());
    let err = delete_attachment(&transport, args(json!({ "attachment_id": ID })))
        .await
        .expect_err("the daemon refused");
    assert_eq!(err.code(), "attachment_not_found", "{err:?}");
}
