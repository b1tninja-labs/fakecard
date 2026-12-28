//! The link: a stand-in for `vpcd` on a loopback socket, speaking its framing.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::thread;

use fakecard::card::{ATR_FAKE, Card};
use fakecard::vpcd::serve;

fn send(link: &mut TcpStream, message: &[u8]) {
    let length = u16::try_from(message.len()).unwrap();
    link.write_all(&length.to_be_bytes()).unwrap();
    link.write_all(message).unwrap();
}

fn receive(link: &mut TcpStream) -> Vec<u8> {
    let mut length = [0; 2];
    link.read_exact(&mut length).unwrap();
    let mut message = vec![0; usize::from(u16::from_be_bytes(length))];
    link.read_exact(&mut message).unwrap();
    message
}

#[test]
fn controls_atr_and_commands() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let card = thread::spawn(move || {
        let mut link = TcpStream::connect(address).unwrap();
        let mut log = Vec::new();
        serve(&mut link, &mut Card::new(ATR_FAKE.to_vec()), &mut log).unwrap();
        String::from_utf8(log).unwrap()
    });
    let (mut host, _) = listener.accept().unwrap();

    send(&mut host, &[0x01]);
    send(&mut host, &[0x04]);
    assert_eq!(receive(&mut host), ATR_FAKE);
    send(
        &mut host,
        &[
            0x00, 0xA4, 0x04, 0x00, 0x09, 0xA0, 0, 0, 0x03, 0x08, 0, 0, 0x10, 0, 0x00,
        ],
    );
    assert!(receive(&mut host).ends_with(&[0x90, 0x00]));
    // A reset deselects: the PIN counter can no longer be asked for.
    send(&mut host, &[0x02]);
    send(&mut host, &[0x00, 0x20, 0x00, 0x80]);
    assert_eq!(receive(&mut host), [0x6A, 0x81]);

    host.shutdown(Shutdown::Both).unwrap();
    let log = card.join().unwrap();
    assert!(log.contains("-- power/reset 2"), "{log}");
    assert!(log.contains("> 00200080\n< 6A81"), "{log}");
}

#[test]
fn a_message_cut_short_is_an_error() {
    struct Short(&'static [u8]);
    impl Read for Short {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(out)
        }
    }
    impl Write for Short {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut card = Card::new(ATR_FAKE.to_vec());
    let mut link = Short(&[0x00, 0x04, 0x00, 0xA4]);
    assert!(serve(&mut link, &mut card, &mut Vec::new()).is_err());
}
