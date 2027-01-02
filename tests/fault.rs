//! Fault rules on the link: a stand-in for `vpcd` sends commands and sees what comes back.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fakecard::card::{ATR_FAKE, Card};
use fakecard::fault::Faults;
use fakecard::vpcd::{End, serve_with};

/// SELECT of the PIV application, SP 800-73-5 Part 2 §3.1.1.
const SELECT: [u8; 15] = [
    0x00, 0xA4, 0x04, 0x00, 0x09, 0xA0, 0, 0, 0x03, 0x08, 0, 0, 0x10, 0, 0x00,
];
/// VERIFY of a wrong PIN: it costs one retry.
const WRONG_PIN: [u8; 13] = [
    0x00, 0x20, 0x00, 0x80, 0x08, b'0', b'0', b'0', b'0', b'0', b'0', 0xFF, 0xFF,
];
/// VERIFY with no data: the retries left, without using one.
const RETRIES_LEFT: [u8; 4] = [0x00, 0x20, 0x00, 0x80];

/// The card end in a thread and the host end here. The thread closes its link when a rule ends it.
fn start(rules: &str) -> (TcpStream, JoinHandle<(End, String)>) {
    let mut faults = Faults::parse(rules.as_bytes()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let card = thread::spawn(move || {
        let mut link = TcpStream::connect(address).unwrap();
        let mut log = Vec::new();
        let mut card = Card::new(ATR_FAKE.to_vec());
        let end = serve_with(&mut link, &mut card, &mut faults, &mut log).unwrap();
        (end, String::from_utf8(log).unwrap())
    });
    let (host, _) = listener.accept().unwrap();
    host.set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    (host, card)
}

fn send(link: &mut TcpStream, message: &[u8]) {
    let length = u16::try_from(message.len()).unwrap();
    let mut framed = length.to_be_bytes().to_vec();
    framed.extend_from_slice(message);
    link.write_all(&framed).unwrap();
}

fn exchange(link: &mut TcpStream, command: &[u8]) -> Vec<u8> {
    send(link, command);
    let mut length = [0; 2];
    link.read_exact(&mut length).unwrap();
    let mut message = vec![0; usize::from(u16::from_be_bytes(length))];
    link.read_exact(&mut message).unwrap();
    message
}

#[test]
fn a_replaced_command_does_not_reach_the_card() {
    let (mut host, card) = start("00 20 00 80 sw 6983 skip=1 times=1");
    exchange(&mut host, &SELECT);
    assert_eq!(exchange(&mut host, &RETRIES_LEFT), [0x63, 0xC3]);
    assert_eq!(exchange(&mut host, &WRONG_PIN), [0x69, 0x83]);
    // Had the card seen the wrong PIN, two retries would be left.
    assert_eq!(exchange(&mut host, &RETRIES_LEFT), [0x63, 0xC3]);
    drop(host);
    let (end, log) = card.join().unwrap();
    assert_eq!(end, End::Closed);
    assert_eq!(log.matches("!! faulted by line 1").count(), 1, "{log}");
    assert!(log.contains("card not asked\n< 6983\n"), "{log}");
}

#[test]
fn a_delayed_reply_is_the_cards_and_late() {
    let (mut host, card) = start("00 20 * * delay 300");
    exchange(&mut host, &SELECT);
    let sent = Instant::now();
    assert_eq!(exchange(&mut host, &WRONG_PIN), [0x63, 0xC2]);
    assert!(sent.elapsed() >= Duration::from_millis(300));
    drop(host);
    let (_, log) = card.join().unwrap();
    assert!(log.contains("reply delayed 300 ms\n< 63C2\n"), "{log}");
}

#[test]
fn a_truncated_reply_is_the_start_of_the_cards() {
    let (mut host, card) = start("00 A4 * * truncate 3 skip=1\n00 20 * * truncate 9");
    let whole = exchange(&mut host, &SELECT);
    assert_eq!(exchange(&mut host, &SELECT), whole[..3]);
    assert_eq!(exchange(&mut host, &RETRIES_LEFT), [0x63, 0xC3]);
    drop(host);
    let (_, log) = card.join().unwrap();
    let expected = format!("reply truncated, 3 of {} bytes", whole.len());
    assert!(log.contains(&expected), "{log}");
    assert!(log.contains("reply truncated, 2 of 2 bytes"), "{log}");
}

/// The host sees the link close with no reply, and the card end says how it ended.
fn ends(rule: &str) -> (End, String) {
    let (mut host, card) = start(rule);
    exchange(&mut host, &SELECT);
    send(&mut host, &WRONG_PIN);
    let mut rest = Vec::new();
    host.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty(), "{rest:02X?}");
    card.join().unwrap()
}

#[test]
fn a_dropped_link_gets_no_reply() {
    let (end, log) = ends("00 20 * * drop");
    assert_eq!(end, End::Dropped);
    assert!(log.ends_with("link dropped, card not asked\n"), "{log}");
}

#[test]
fn a_removed_card_gets_no_reply_and_says_how_long() {
    let (end, log) = ends("00 20 * * remove 700");
    assert_eq!(end, End::Removed(Duration::from_millis(700)));
    assert!(
        log.ends_with("card removed for 700 ms, card not asked\n"),
        "{log}"
    );
}

#[test]
fn removal_resets_the_card() {
    // No socket: the same card is served twice, as `main` does.
    struct Wire(std::collections::VecDeque<u8>, Vec<u8>);
    impl Read for Wire {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(out)
        }
    }
    impl Write for Wire {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.1.extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    fn wire(commands: &[&[u8]]) -> Wire {
        let mut bytes = Vec::new();
        for command in commands {
            bytes.extend(u16::try_from(command.len()).unwrap().to_be_bytes());
            bytes.extend_from_slice(command);
        }
        Wire(bytes.into(), Vec::new())
    }
    let mut faults = Faults::parse(b"00 FD * * remove 0").unwrap();
    let mut card = Card::new(ATR_FAKE.to_vec());
    let mut first = wire(&[&SELECT, &[0x00, 0xFD, 0x00, 0x00]]);
    let end = serve_with(&mut first, &mut card, &mut faults, &mut Vec::new()).unwrap();
    assert_eq!(end, End::Removed(Duration::ZERO));
    let mut second = wire(&[&RETRIES_LEFT]);
    serve_with(&mut second, &mut card, &mut faults, &mut Vec::new()).unwrap();
    // Without a reset the application would still be selected and answer 63C3.
    assert_eq!(second.1, [0, 2, 0x6A, 0x81]);
}
