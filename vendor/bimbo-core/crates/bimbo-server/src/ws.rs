use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::IntoResponse;
use bimbo_engine::{BimEngine, ChangeSet, EngineError};
use bimbo_schema::EntityId;
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tracing::{debug, warn};

use crate::dto::{WsClientMessage, WsServerMessage};
use crate::ServerState;

pub const DEFAULT_WS_CHANNEL_CAPACITY: usize = 256;
const OUTBOUND_QUEUE_CAPACITY: usize = 256;

#[derive(Clone, Debug)]
pub struct WsHub {
    capacity: usize,
    channels: Arc<Mutex<HashMap<String, broadcast::Sender<String>>>>,
}

impl Default for WsHub {
    fn default() -> Self {
        Self::new()
    }
}

impl WsHub {
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_WS_CHANNEL_CAPACITY)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            channels: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn subscribe(&self, doc_id: &str) -> broadcast::Receiver<String> {
        let mut guard = match self.channels.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(tx) = guard.get(doc_id) {
            return tx.subscribe();
        }
        let (tx, rx) = broadcast::channel(self.capacity);
        guard.insert(doc_id.to_owned(), tx);
        rx
    }

    pub fn broadcast_change_set(
        &self,
        doc_id: &str,
        change_set: &ChangeSet,
        invalidated_ids: Vec<EntityId>,
    ) {
        let msg = WsServerMessage::ChangeSet {
            doc_id: doc_id.to_owned(),
            change_set: change_set.clone(),
            invalidated_ids,
        };
        let payload = match serde_json::to_string(&msg) {
            Ok(p) => p,
            Err(err) => {
                warn!("failed to serialize WS changeSet for doc '{doc_id}': {err}");
                return;
            }
        };

        let mut guard = match self.channels.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let remove_empty = match guard.get(doc_id) {
            Some(tx) => tx.send(payload).is_err(),
            None => false,
        };
        if remove_empty {
            guard.remove(doc_id);
        }
    }
}

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<ServerState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn send_server_msg(out_tx: &mpsc::Sender<Message>, msg: &WsServerMessage) -> bool {
    let text = match serde_json::to_string(msg) {
        Ok(t) => t,
        Err(err) => {
            warn!("failed to serialize WS server message: {err}");
            return false;
        }
    };
    out_tx.send(Message::Text(text.into())).await.is_ok()
}

async fn handle_socket(socket: WebSocket, state: ServerState) {
    let (mut ws_sink, mut ws_stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::channel::<Message>(OUTBOUND_QUEUE_CAPACITY);

    let writer_task = tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            if ws_sink.send(msg).await.is_err() {
                break;
            }
        }
    });

    let mut subscriptions: HashMap<String, JoinHandle<()>> = HashMap::new();

    while let Some(next_msg) = ws_stream.next().await {
        let msg = match next_msg {
            Ok(m) => m,
            Err(err) => {
                debug!("websocket receive error: {err}");
                break;
            }
        };

        match msg {
            Message::Text(text) => {
                let parsed: Result<WsClientMessage, _> = serde_json::from_str(&text);
                match parsed {
                    Ok(WsClientMessage::Ping) => {
                        if !send_server_msg(&out_tx, &WsServerMessage::Pong).await {
                            break;
                        }
                    }
                    Ok(WsClientMessage::Unsubscribe { doc_id }) => {
                        if let Some(handle) = subscriptions.remove(&doc_id) {
                            handle.abort();
                        }
                    }
                    Ok(WsClientMessage::Subscribe { doc_id, light }) => {
                        if let Some(old_handle) = subscriptions.remove(&doc_id) {
                            old_handle.abort();
                        }

                        let rx = state.ws_hub.subscribe(&doc_id);
                        match state.engine.get_snapshot(&doc_id) {
                            Ok(model) => {
                                let initial_msg = if light {
                                    WsServerMessage::Subscribed {
                                        doc_id: doc_id.clone(),
                                        revision: model.revision,
                                    }
                                } else {
                                    WsServerMessage::Snapshot {
                                        doc_id: doc_id.clone(),
                                        model,
                                    }
                                };
                                if !send_server_msg(&out_tx, &initial_msg).await {
                                    break;
                                }
                                let task = spawn_forwarder(
                                    doc_id.clone(),
                                    rx,
                                    Arc::clone(&state.engine),
                                    out_tx.clone(),
                                );
                                subscriptions.insert(doc_id, task);
                            }
                            Err(EngineError::DocumentNotFound(_)) => {
                                drop(rx);
                                let err_msg = WsServerMessage::Error {
                                    code: "NOT_FOUND".to_owned(),
                                    message: format!("document not found: {doc_id}"),
                                };
                                if !send_server_msg(&out_tx, &err_msg).await {
                                    break;
                                }
                            }
                            Err(err) => {
                                drop(rx);
                                let err_msg = WsServerMessage::Error {
                                    code: "INTERNAL_ERROR".to_owned(),
                                    message: err.to_string(),
                                };
                                if !send_server_msg(&out_tx, &err_msg).await {
                                    break;
                                }
                            }
                        }
                    }
                    Err(err) => {
                        let err_msg = WsServerMessage::Error {
                            code: "INVALID_MESSAGE".to_owned(),
                            message: err.to_string(),
                        };
                        if !send_server_msg(&out_tx, &err_msg).await {
                            break;
                        }
                    }
                }
            }
            Message::Close(_) => break,
            Message::Ping(_) | Message::Pong(_) | Message::Binary(_) => {}
        }
    }

    for (_, handle) in subscriptions {
        handle.abort();
    }
    drop(out_tx);
    let _ = writer_task.await;
}

fn spawn_forwarder(
    doc_id: String,
    mut rx: broadcast::Receiver<String>,
    engine: Arc<BimEngine>,
    out_tx: mpsc::Sender<Message>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(payload) => {
                    if out_tx.send(Message::Text(payload.into())).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    warn!("WS subscriber lagged on doc '{doc_id}' (skipped {skipped} message(s))");
                    let current_revision = engine
                        .get_snapshot(&doc_id)
                        .map(|m| m.revision)
                        .unwrap_or(0);
                    let resync = WsServerMessage::ResyncRequired {
                        doc_id: doc_id.clone(),
                        current_revision,
                    };
                    if !send_server_msg(&out_tx, &resync).await {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}
