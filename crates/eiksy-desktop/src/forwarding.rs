//! Loopback-only listeners. Each client owns a fresh verified SSH transport,
//! so a slow stream cannot stall the terminal or another forwarded stream.
use super::{connect_ssh_profile, msg, Desktop, Result, Shared};
use eiksy_core::ssh_tunnel::forward_tcp;
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
    thread,
    time::Duration,
};

type Destination = (String, u16);
const TIMEOUT: Duration = Duration::from_secs(10);

pub struct Rule {
    pub session: String,
    pub target: Option<Destination>,
    pub error: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
}
impl Drop for Rule {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn validate(host: &str, port: u16) -> Result<()> {
    if port == 0
        || host.is_empty()
        || host.len() > 253
        || host
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '/')
    {
        return Err("Enter a host and a port between 1 and 65535".into());
    }
    Ok(())
}

fn socks(stream: &mut (impl Read + Write)) -> Result<Destination> {
    let mut head = [0; 2];
    stream.read_exact(&mut head).map_err(msg)?;
    if head[0] != 5 {
        return Err("Expected SOCKS5".into());
    }
    let mut methods = vec![0; head[1] as usize];
    stream.read_exact(&mut methods).map_err(msg)?;
    if !methods.contains(&0) {
        stream.write_all(&[5, 255]).map_err(msg)?;
        return Err("Unsupported SOCKS authentication".into());
    }
    stream.write_all(&[5, 0]).map_err(msg)?;
    let mut request = [0; 4];
    stream.read_exact(&mut request).map_err(msg)?;
    if request[..3] != [5, 1, 0] {
        reply(stream, 7)?;
        return Err("Only SOCKS5 CONNECT is supported".into());
    }
    let host = match request[3] {
        1 => {
            let mut ip = [0; 4];
            stream.read_exact(&mut ip).map_err(msg)?;
            Ipv4Addr::from(ip).to_string()
        }
        4 => {
            let mut ip = [0; 16];
            stream.read_exact(&mut ip).map_err(msg)?;
            Ipv6Addr::from(ip).to_string()
        }
        3 => {
            let mut len = [0];
            stream.read_exact(&mut len).map_err(msg)?;
            let mut name = vec![0; len[0] as usize];
            stream.read_exact(&mut name).map_err(msg)?;
            String::from_utf8(name).map_err(msg)?
        }
        _ => {
            reply(stream, 8)?;
            return Err("Unsupported SOCKS address".into());
        }
    };
    let mut bytes = [0; 2];
    stream.read_exact(&mut bytes).map_err(msg)?;
    let port = u16::from_be_bytes(bytes);
    validate(&host, port)?;
    Ok((host, port))
}
fn reply(stream: &mut impl Write, code: u8) -> Result<()> {
    stream
        .write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0])
        .map_err(msg)
}

type Owner = Weak<Mutex<Desktop>>;
#[derive(Clone)]
enum Source {
    Session(String),
    Profile(String),
}
fn serve(
    mut client: TcpStream,
    owner: Owner,
    source: &Source,
    target: Option<Destination>,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    client.set_read_timeout(Some(TIMEOUT)).map_err(msg)?;
    client.set_write_timeout(Some(TIMEOUT)).map_err(msg)?;
    let dynamic = target.is_none();
    let (host, port) = match target {
        Some(dest) => dest,
        None => socks(&mut client)?,
    };
    let upstream = {
        let shared = owner.upgrade().ok_or("Workspace closed")?;
        let d = shared.lock().map_err(|_| "Workspace unavailable")?;
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        let id = match source {
            Source::Session(key) => &d.tabs.get(key).ok_or("Session closed")?.0,
            Source::Profile(id) => id,
        };
        let profiles = &d.app.workspace.document().sessions;
        let p = profiles
            .iter()
            .find(|p| &p.id == id)
            .ok_or("Missing profile")?;
        connect_ssh_profile(
            p,
            profiles,
            &d.app.storage,
            &d.app.known_hosts,
            TIMEOUT,
            TIMEOUT,
        )
    };
    let upstream = match upstream {
        Ok(s) => s,
        Err(e) => {
            if dynamic {
                reply(&mut client, 1)?;
            }
            return Err(msg(e));
        }
    };
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    let mut response = client.try_clone().map_err(msg)?;
    let mut opened = Err("SSH channel failed".into());
    forward_tcp(upstream, client, &host, port, TIMEOUT, stop, |result| {
        opened = result.map_err(msg);
        !dynamic || reply(&mut response, if opened.is_ok() { 0 } else { 5 }).is_ok()
    });
    opened
}

impl Rule {
    pub fn start(
        shared: &Shared,
        session: String,
        port: u16,
        target: Option<Destination>,
    ) -> Result<Self> {
        if port == 0 {
            return Err("Choose a local port from 1 to 65535".into());
        }
        Ok(Self::listen(shared, Source::Session(session), port, target)?.0)
    }

    pub fn database(shared: &Shared, profile: String, target: Destination) -> Result<(Self, u16)> {
        Self::listen(shared, Source::Profile(profile), 0, Some(target))
    }

    fn listen(
        shared: &Shared,
        source: Source,
        port: u16,
        target: Option<Destination>,
    ) -> Result<(Self, u16)> {
        if let Some((host, port)) = &target {
            validate(host, *port)?;
        }
        let listener = TcpListener::bind(("127.0.0.1", port)).map_err(msg)?;
        let bound = listener.local_addr().map_err(msg)?.port();
        listener.set_nonblocking(true).map_err(msg)?;
        let owner = Arc::downgrade(shared);
        let stop = Arc::new(AtomicBool::new(false));
        let error = Arc::new(Mutex::new(None));
        let rule = Self {
            session: match &source {
                Source::Session(id) => id.clone(),
                Source::Profile(_) => String::new(),
            },
            target: target.clone(),
            stop: stop.clone(),
            error: error.clone(),
        };
        thread::Builder::new()
            .name("port-forward".into())
            .spawn(move || {
                let mut workers: Vec<thread::JoinHandle<()>> = Vec::new();
                while !stop.load(Ordering::Acquire) {
                    workers.retain(|w| !w.is_finished());
                    match listener.accept() {
                        Ok((socket, _)) if workers.len() < 16 => {
                            let (owner, id, dest, stop, error) = (
                                owner.clone(),
                                source.clone(),
                                target.clone(),
                                stop.clone(),
                                error.clone(),
                            );
                            if let Ok(worker) = thread::Builder::new().spawn(move || {
                                if let Err(e) = serve(socket, owner, &id, dest, stop) {
                                    if let Ok(mut slot) = error.lock() {
                                        *slot = Some(e);
                                    }
                                }
                            }) {
                                workers.push(worker);
                            }
                        }
                        Ok(_) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(35))
                        }
                        Err(e) => {
                            if let Ok(mut slot) = error.lock() {
                                *slot = Some(msg(e));
                            }
                            break;
                        }
                    }
                }
            })
            .map_err(msg)?;
        Ok((rule, bound))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    struct Peer(Cursor<Vec<u8>>, Vec<u8>);
    impl Read for Peer {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(b)
        }
    }
    impl Write for Peer {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.1.write(b)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    #[test]
    fn socks_keeps_dns_remote_and_refuses_udp() {
        let mut peer = Peer(
            Cursor::new(vec![5, 1, 0, 5, 1, 0, 3, 3, 100, 98, 49, 0, 80]),
            vec![],
        );
        assert_eq!(socks(&mut peer).unwrap(), ("db1".into(), 80));
        assert_eq!(peer.1, [5, 0]);
        let mut udp = Peer(Cursor::new(vec![5, 1, 0, 5, 3, 0, 1]), vec![]);
        assert!(socks(&mut udp).is_err());
        assert_eq!(udp.1[3], 7);
    }
}
