//! `fakecard`: connects to a `vpcd` on loopback and is the card in its reader until the link closes.

use std::io::{self, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use fakecard::card::{Card, parse_atr};

const USAGE: &str = "usage: fakecard [--vpcd 127.0.0.1:35963] [--atr fake|usb|pivkey|<hex>]
A fake PIV card for testing PC/SC clients. It protects nothing: PIN 123456, PUK 12345678,
management key 010203040506070801020304050607080102030405060708.";

/// The port `vpcd` listens on unless its reader configuration says otherwise.
const DEFAULT_VPCD: &str = "127.0.0.1:35963";

/// How long to wait for `vpcd` to start listening.
const CONNECT_FOR: Duration = Duration::from_secs(10);

struct Options {
    vpcd: SocketAddr,
    atr: Vec<u8>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut vpcd = DEFAULT_VPCD.to_string();
    let mut atr = "fake".to_string();
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--vpcd" => &mut vpcd,
            "--atr" => &mut atr,
            _ => return Err(format!("unknown argument {flag}")),
        };
        *slot = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
    }
    let vpcd: SocketAddr = vpcd
        .parse()
        .map_err(|_| format!("{vpcd} is not an address and port"))?;
    if !vpcd.ip().is_loopback() {
        return Err(format!("{vpcd} is not a loopback address"));
    }
    let atr = parse_atr(&atr).ok_or_else(|| format!("{atr} is not an ATR"))?;
    Ok(Options { vpcd, atr })
}

fn connect(address: SocketAddr) -> io::Result<TcpStream> {
    let deadline = Instant::now() + CONNECT_FOR;
    loop {
        match TcpStream::connect(address) {
            Ok(link) => return Ok(link),
            Err(e) if Instant::now() >= deadline => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

fn run(options: Options) -> io::Result<()> {
    let mut link = connect(options.vpcd)?;
    link.set_nodelay(true)?;
    let mut log = io::stdout().lock();
    writeln!(log, "connected to {}", options.vpcd)?;
    fakecard::vpcd::serve(&mut link, &mut Card::new(options.atr), &mut log)
}

fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fakecard: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    fn args(list: &[&str]) -> Result<super::Options, String> {
        parse(list.iter().map(ToString::to_string))
    }

    #[test]
    fn only_loopback_is_accepted() {
        assert!(args(&[]).is_ok());
        assert!(args(&["--vpcd", "[::1]:35963"]).is_ok());
        assert!(args(&["--vpcd", "192.0.2.1:35963"]).is_err());
        assert!(args(&["--vpcd", "0.0.0.0:35963"]).is_err());
    }

    #[test]
    fn a_bad_argument_is_refused() {
        assert!(args(&["--atr"]).is_err());
        assert!(args(&["--atr", "zz"]).is_err());
        assert!(args(&["--pin", "000000"]).is_err());
    }
}
