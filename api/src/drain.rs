//! Reads what is left of a request's body before an error is answered.
//!
//! A request can be refused before its body is read, a bad token on an upload
//! for one. Closing the connection while a proxy is still sending makes the
//! proxy answer 502 instead of passing the refusal on.

use std::{
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use axum::{
    body::{Body, BodyDataStream, Bytes},
    extract::Request,
    middleware::Next,
    response::Response,
};
use futures_util::{Stream, StreamExt};
use tokio::sync::oneshot;

/// The longest a refused caller may take to finish sending.
const TIME: Duration = Duration::from_secs(30);

/// A request body that is handed back, not dropped, when its reader is done.
struct Returned {
    data: Option<BodyDataStream>,
    back: Option<oneshot::Sender<BodyDataStream>>,
}

impl Stream for Returned {
    type Item = Result<Bytes, axum::Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match self.data.as_mut() {
            Some(data) => data.poll_next_unpin(cx),
            None => Poll::Ready(None),
        }
    }
}

impl Drop for Returned {
    fn drop(&mut self) {
        if let (Some(data), Some(back)) = (self.data.take(), self.back.take()) {
            // Nobody is waiting if the request itself was abandoned.
            let _ = back.send(data);
        }
    }
}

/// Before an error is answered, reads and discards up to `limit` bytes of
/// whatever the handler left unread.
pub(crate) async fn layer(limit: usize, request: Request, next: Next) -> Response {
    let (back, unread) = oneshot::channel();
    let request = request.map(|body| {
        Body::from_stream(Returned {
            data: Some(body.into_data_stream()),
            back: Some(back),
        })
    });
    let response = next.run(request).await;
    let status = response.status();
    if (status.is_client_error() || status.is_server_error())
        && let Ok(mut data) = { unread }.try_recv()
    {
        let discard = async {
            let mut left = limit;
            while let Some(Ok(chunk)) = data.next().await {
                match left.checked_sub(chunk.len()) {
                    Some(rest) => left = rest,
                    None => break,
                }
            }
        };
        let _ = tokio::time::timeout(TIME, discard).await;
    }
    response
}
