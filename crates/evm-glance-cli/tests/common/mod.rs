//! Local JSON-RPC fixture for subprocess tests. Axum serves keep-alive
//! connections independently, including the concurrent calls of one overview.
//! Assertions stay on the test thread. It controls exactly when each reply
//! is released and can hold individual requests to simulate stalled nodes.
use std::{net::SocketAddr, sync::mpsc, time::Duration};

use axum::{Json, Router, http::Uri, routing::post};
use serde_json::Value;
use tokio::{runtime, sync::oneshot};

pub struct Server {
    pub addr: SocketAddr,
    pending: mpsc::Receiver<Request>,
    _runtime: runtime::Runtime,
}

pub struct Request {
    pub uri: Uri,
    pub rpc: Value,
    reply: oneshot::Sender<Value>,
}

impl Request {
    pub fn respond(self, mut body: Value) {
        body["jsonrpc"] = "2.0".into();
        body["id"] = self.rpc["id"].clone();
        // The CLI may already have cancelled a losing request.
        let _ = self.reply.send(body);
    }
}

impl Server {
    pub fn new() -> Self {
        let rt = runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let listener = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, pending) = mpsc::channel();
        let app = Router::new().fallback(post(move |uri: Uri, Json(rpc): Json<Value>| {
            let (reply, answer) = oneshot::channel();
            let _ = tx.send(Request { uri, rpc, reply });
            async move { Json(answer.await.unwrap_or_default()) }
        }));
        rt.spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            addr,
            pending,
            _runtime: rt,
        }
    }

    pub fn recv(&self) -> Option<Request> {
        self.pending.recv_timeout(Duration::from_millis(10)).ok()
    }
}
