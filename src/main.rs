//! `fakecard`: connects to a `vpcd` on loopback and is the card in its reader until the link closes.

use std::io::{self, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use fakecard::card::{Card, parse_atr};
use fakecard::fault::Faults;
use fakecard::profile::Profile;
use fakecard::vpcd::{End, serve_with};

const USAGE: &str =
    "usage: fakecard [--vpcd 127.0.0.1:35963] [--atr fake|usb|pivkey|<hex>] [--standard]
       [--profile default|provisioned|standard|pin-last-try|pin-blocked|locked] [--faults <path>]
A fake PIV card for testing PC/SC clients. It protects nothing: PIN 123456, PUK 12345678,
management key 010203040506070801020304050607080102030405060708.
--standard leaves out the Discovery Object and what Yubico's clients need, from any profile.
--profile picks a ready-made card; --atr and --standard apply on top of it.
--faults loads fault injection rules (README.md).";

/// The port `vpcd` listens on unless its reader configuration says otherwise.
const DEFAULT_VPCD: &str = "127.0.0.1:35963";

/// How long to wait for `vpcd` to start listening.
const CONNECT_FOR: Duration = Duration::from_secs(10);

struct Options {
    vpcd: SocketAddr,
    atr: Vec<u8>,
    standard: bool,
    faults: Faults,
    profile: Profile,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut vpcd = DEFAULT_VPCD.to_string();
    let mut atr = "fake".to_string();
    let mut standard = false;
    let mut faults = None;
    let mut profile = "default".to_string();
    while let Some(flag) = args.next() {
        if flag == "--standard" {
            standard = true;
            continue;
        }
        if flag == "--faults" {
            let path = args.next().ok_or("--faults needs a value")?;
            if faults.replace(Faults::load(Path::new(&path))?).is_some() {
                return Err("--faults was given twice".into());
            }
            continue;
        }
        let slot = match flag.as_str() {
            "--vpcd" => &mut vpcd,
            "--atr" => &mut atr,
            "--profile" => &mut profile,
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
    let profile = Profile::parse(&profile).ok_or_else(|| format!("{profile} is not a profile"))?;
    Ok(Options {
        vpcd,
        atr,
        standard,
        faults: faults.unwrap_or_default(),
        profile,
    })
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
    let mut log = io::stdout().lock();
    let mut faults = options.faults;
    let mut card = Card::with_profile(options.profile, options.atr, options.standard);
    loop {
        let mut link = connect(options.vpcd)?;
        link.set_nodelay(true)?;
        writeln!(log, "connected to {}", options.vpcd)?;
        match serve_with(&mut link, &mut card, &mut faults, &mut log)? {
            End::Closed | End::Dropped => return Ok(()),
            End::Removed(away) => {
                drop(link);
                std::thread::sleep(away);
            }
        }
    }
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
    use super::{Profile, parse};

    fn args(list: &[&str]) -> Result<super::Options, String> {
        parse(list.iter().map(ToString::to_string))
    }

    #[test]
    fn only_loopback_is_accepted() {
        assert!(args(&[]).is_ok());
        assert!(!args(&[]).unwrap().standard);
        assert!(args(&["--standard"]).unwrap().standard);
        assert!(args(&["--vpcd", "[::1]:35963"]).is_ok());
        assert!(args(&["--vpcd", "192.0.2.1:35963"]).is_err());
        assert!(args(&["--vpcd", "0.0.0.0:35963"]).is_err());
    }

    #[test]
    fn a_fault_file_that_cannot_be_read_is_refused() {
        assert!(args(&["--faults"]).is_err());
        assert!(args(&["--faults", "no/such/file"]).is_err());
    }

    #[test]
    fn a_profile_is_chosen_by_name_beside_the_other_flags() {
        assert_eq!(args(&[]).unwrap().profile, Profile::Default);
        let o = args(&["--standard", "--profile", "locked", "--atr", "usb"]).unwrap();
        assert_eq!(o.profile, Profile::Locked);
        assert!(o.standard);
        assert_eq!(o.atr, fakecard::card::ATR_USB);
        assert!(args(&["--profile"]).is_err());
        assert!(args(&["--profile", "gold"]).is_err());
    }

    #[test]
    fn a_bad_argument_is_refused() {
        assert!(args(&["--atr"]).is_err());
        assert!(args(&["--atr", "zz"]).is_err());
        assert!(args(&["--pin", "000000"]).is_err());
    }
}
