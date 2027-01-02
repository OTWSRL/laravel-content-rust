//! What this package writes to the log, and that a client who hangs up can't have a change without its line.

use std::fmt::{Debug, Write as _};
use std::future::{IntoFuture, poll_fn};
use std::pin::pin;
use std::sync::{Mutex, Once};
use std::task::Poll;

use laravel::testing::TestRequest;
use laravel::testing::prelude::*;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// Every line this package logged, as `field=value` pairs.
static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Keeps the package's log lines, for the whole test binary: a change is recorded by a task of
/// its own, on whichever thread runs it. Lines are told apart by when they were written, so a file whose
/// tests read them has one test.
struct Kept;

struct Line<'a>(&'a mut String);

impl Visit for Line<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        let _ = write!(self.0, "{}={value:?} ", field.name());
    }
}

impl Subscriber for Kept {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_event() && metadata.target().starts_with("otwdesign_content")
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = String::new();
        event.record(&mut Line(&mut line));
        LINES.lock().unwrap().push(line);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

pub fn keep_the_log() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| tracing::subscriber::set_global_default(Kept).expect("no other log is installed"));
}

/// The lines logged since the last call.
pub fn logged() -> Vec<String> {
    std::mem::take(&mut *LINES.lock().unwrap())
}

/// Sends a request and leaves after it has been waited on `waits` times, as a client that hangs
/// up does: the framework stops the handler where it stands. `None` when it was cut.
async fn cut_after<F: Future>(waits: usize, request: F) -> Option<F::Output> {
    let mut request = pin!(request);
    let mut left = waits;

    poll_fn(|context| {
        if let Poll::Ready(answer) = request.as_mut().poll(context) {
            return Poll::Ready(Some(answer));
        }
        if left == 0 {
            return Poll::Ready(None);
        }
        left -= 1;

        Poll::Pending
    })
    .await
}

/// Sends the request `send` makes, cut after no wait, after one, and so on until one is let
/// through. Wherever it was cut, the change was made and logged, or not made at all: `changed`
/// says whether it was made.
pub async fn cut_at_every_wait(
    what: &str,
    send: impl AsyncFn(usize) -> laravel::Result<TestRequest>,
    changed: impl AsyncFn(usize) -> laravel::Result<bool>,
) -> laravel::Result<()> {
    let (mut made, mut cut) = (0, 0);
    for waits in 0..400 {
        let answered = cut_after(waits, send(waits).await?.into_future()).await.is_some();
        // The change, if it is on its way, is given the time to end.
        let mut lines = 0;
        for _ in 0..60 {
            laravel::task::sleep(5.milliseconds()).await;
            lines += logged().len();
            if lines > 0 {
                break;
            }
        }
        let changed = changed(waits).await?;
        assert_eq!(
            usize::from(changed),
            lines,
            "{what} cut after {waits} waits: changed {changed}, logged {lines} times"
        );
        made += usize::from(changed);
        cut += usize::from(!answered);
        if answered {
            assert!(changed, "{what} that was answered was made");
            break;
        }
    }
    assert!(cut > 0, "{what} was cut at some wait");
    assert!(made > 0, "{what} was made at some wait");

    Ok(())
}
