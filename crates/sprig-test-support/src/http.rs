//! A small HTTP/1.1 server on `127.0.0.1` for tests of remote images
//! (#59). Tests use it instead of the internet.
//!
//! Each path has a fixed [`Route`]. The server counts the requests, so a
//! test can check that no request was made. [`TestServer::hold`] keeps all
//! answers back until [`TestServer::release`], so a test can see the state
//! before the answer comes.

use std::{
    collections::HashMap,
    io::{BufRead as _, BufReader, Write as _},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

/// How often the accept loop and a stalled answer check whether the server
/// stopped.
const POLL: Duration = Duration::from_millis(5);

/// The answer for one path.
#[derive(Clone, Debug)]
pub struct Route {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    stall: bool,
    no_length: bool,
}

impl Route {
    /// `200 OK` with `body`.
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: body.into(),
            stall: false,
            no_length: false,
        }
    }

    /// `status` with an empty body.
    pub fn status(status: u16) -> Self {
        Self {
            status,
            ..Self::ok(Vec::new())
        }
    }

    /// `302 Found` to `location`.
    pub fn redirect(location: &str) -> Self {
        Self::status(302).header("Location", location)
    }

    /// No answer: the server reads the request and then waits until it
    /// stops (for time limit tests).
    pub fn stall() -> Self {
        Self {
            stall: true,
            ..Self::ok(Vec::new())
        }
    }

    /// The same answer with no `Content-Length`: the end of the body is the
    /// end of the connection.
    pub fn no_length(mut self) -> Self {
        self.no_length = true;
        self
    }

    /// The same answer with one more header.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

#[derive(Default)]
struct Gate {
    held: Mutex<bool>,
    changed: Condvar,
}

/// A running test server. It stops when dropped.
pub struct TestServer {
    addr: SocketAddr,
    requests: Arc<AtomicUsize>,
    heads: Arc<Mutex<Vec<String>>>,
    gate: Arc<Gate>,
    stopped: Arc<AtomicBool>,
}

impl TestServer {
    /// Start a server with `routes` (path → answer). Other paths get `404`.
    pub fn start<'a>(routes: impl IntoIterator<Item = (&'a str, Route)>) -> Self {
        let routes: HashMap<String, Route> = routes
            .into_iter()
            .map(|(path, route)| (path.to_owned(), route))
            .collect();
        let routes = Arc::new(routes);
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a test port");
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = Self {
            addr,
            requests: Arc::default(),
            heads: Arc::default(),
            gate: Arc::default(),
            stopped: Arc::default(),
        };
        let (requests, paths, gate, stopped) = (
            server.requests.clone(),
            server.heads.clone(),
            server.gate.clone(),
            server.stopped.clone(),
        );
        thread::spawn(move || {
            while !stopped.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let (routes, requests, paths, gate, stopped) = (
                            routes.clone(),
                            requests.clone(),
                            paths.clone(),
                            gate.clone(),
                            stopped.clone(),
                        );
                        thread::spawn(move || {
                            serve(stream, &routes, &requests, &paths, &gate, &stopped)
                        });
                    }
                    Err(_) => thread::sleep(POLL),
                }
            }
        });
        server
    }

    /// The URL of `path` (which starts with `/`) on this server.
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    /// How many requests the server got.
    pub fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }

    /// The paths of the requests, in order.
    pub fn paths(&self) -> Vec<String> {
        self.heads()
            .iter()
            .map(|head| request_path(head).to_owned())
            .collect()
    }

    /// The request line and headers of each request, in order, as the
    /// server got them.
    pub fn heads(&self) -> Vec<String> {
        self.heads.lock().unwrap().clone()
    }

    /// Keep all answers back until [`Self::release`].
    pub fn hold(&self) {
        *self.gate.held.lock().unwrap() = true;
    }

    /// Send the answers that [`Self::hold`] kept back.
    pub fn release(&self) {
        *self.gate.held.lock().unwrap() = false;
        self.gate.changed.notify_all();
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.release();
    }
}

fn serve(
    stream: TcpStream,
    routes: &HashMap<String, Route>,
    requests: &AtomicUsize,
    heads: &Mutex<Vec<String>>,
    gate: &Gate,
    stopped: &AtomicBool,
) {
    stream.set_nonblocking(false).ok();
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    // Read the request line and the headers up to the empty line.
    let mut head = String::new();
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) if line == "\r\n" => break,
            Ok(_) => head.push_str(&line),
        }
    }
    let path = request_path(&head).to_owned();
    requests.fetch_add(1, Ordering::SeqCst);
    heads.lock().unwrap().push(head);
    let route = routes
        .get(&path)
        .cloned()
        .unwrap_or_else(|| Route::status(404));
    let mut held = gate.held.lock().unwrap();
    while *held && !stopped.load(Ordering::SeqCst) {
        held = gate.changed.wait(held).unwrap();
    }
    drop(held);
    if route.stall {
        while !stopped.load(Ordering::SeqCst) {
            thread::sleep(POLL);
        }
        return;
    }
    let mut out = stream;
    let mut head = format!("HTTP/1.1 {} X\r\nConnection: close\r\n", route.status);
    if !route.no_length {
        head.push_str(&format!("Content-Length: {}\r\n", route.body.len()));
    }
    for (name, value) in &route.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    out.write_all(head.as_bytes()).ok();
    out.write_all(&route.body).ok();
    out.flush().ok();
}

/// The path in the request line of `head`.
fn request_path(head: &str) -> &str {
    head.split_whitespace().nth(1).unwrap_or("/")
}
