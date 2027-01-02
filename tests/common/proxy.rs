//! Something that stands in front of a database server and lets everything by but what a test wants to go wrong.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// What becomes of something that is sent to the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Does {
    Passes,
    /// It reaches the server, and its answer nobody.
    Loses,
    /// It doesn't get there, and nothing on its connection does after that.
    Swallows,
    /// Its connection ends in its place.
    Cuts,
}

/// Whether `sent` holds one of `words`, as they are sent.
pub fn holds(sent: &[u8], words: &[&str]) -> bool {
    words
        .iter()
        .any(|words| sent.windows(words.len()).any(|part| part == words.as_bytes()))
}

/// Stands in front of `server`, asks `does` about all that is sent to it, and gives the address it is at.
pub fn in_front_of(server: &str, does: impl Fn(&[u8]) -> Does + Clone + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("its address").port();
    let server = server.to_owned();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let Ok(server) = TcpStream::connect(&server) else {
                continue;
            };
            // A server that is asked in two small pieces waits for the second, and on Linux that is held back for 40 ms.
            for side in [&client, &server] {
                side.set_nodelay(true).expect("a connection");
            }
            let (from_client, to_client) = (client.try_clone().expect("a copy"), client);
            let (from_server, to_server) = (server.try_clone().expect("a copy"), server);
            let does = does.clone();
            std::thread::spawn(move || carries(from_client, to_server, does));
            std::thread::spawn(move || carries(from_server, to_client, |_| Does::Passes));
        }
    });

    format!("127.0.0.1:{port}")
}

/// Has a change stop when all of it is done and nothing is kept yet, until the test lets it go on.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<AtomicU8>);

impl Stop {
    const NONE: u8 = 0;
    const THE_NEXT: u8 = 1;
    const STANDS: u8 = 2;

    /// Stands in front of `server`.
    pub fn in_front_of(&self, server: &str) -> String {
        let stop = self.clone();

        in_front_of(server, move |sent| {
            if holds(sent, &["COMMIT"]) && stop.turns(Self::THE_NEXT, Self::STANDS) {
                let begun = Instant::now();
                while stop.0.load(Ordering::SeqCst) == Self::STANDS && begun.elapsed() < Duration::from_secs(20) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }

            Does::Passes
        })
    }

    fn turns(&self, from: u8, to: u8) -> bool {
        self.0
            .compare_exchange(from, to, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    /// The next change that is about to be kept is the one.
    pub fn the_next(&self) {
        assert!(self.turns(Self::NONE, Self::THE_NEXT), "one change at a time stops");
    }

    /// Waits until it stands.
    pub async fn stands(&self) {
        let begun = Instant::now();
        while self.0.load(Ordering::SeqCst) != Self::STANDS {
            assert!(begun.elapsed() < Duration::from_secs(10), "no change came to be kept");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    pub fn goes_on(&self) {
        assert!(self.turns(Self::STANDS, Self::NONE), "a change stands");
    }
}

fn carries(mut from: TcpStream, mut to: TcpStream, asks: impl Fn(&[u8]) -> Does) {
    let mut held = vec![0; 1 << 16];
    while let Ok(read) = from.read(&mut held) {
        if read == 0 {
            break;
        }
        let does = asks(&held[..read]);
        if does == Does::Swallows {
            std::thread::sleep(Duration::from_mins(2));
            break;
        }
        if does != Does::Passes {
            // Nobody hears what the server says to it.
            let _ = from.shutdown(Shutdown::Both);
        }
        if does == Does::Cuts || to.write_all(&held[..read]).is_err() {
            break;
        }
        if does == Does::Loses {
            std::thread::sleep(Duration::from_millis(500));
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Both);
}
