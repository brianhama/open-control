#![cfg(unix)]

use c4_system::adapters::{ButtonInput, IoSystemAdapter, UnixButtonInput};
use c4_system::discovery::{DiscoveryEndpoint, PacketKind, native_ssdp_notification};
use c4_system::{ButtonState, Request, SystemAdapter, SystemService};
use std::cell::RefCell;
use std::io::{self, Write};
use std::net::SocketAddr;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::time::Duration;

fn addr() -> SocketAddr {
    ([127, 0, 0, 1], 0).into()
}

#[test]
fn real_button_input_is_nonblocking_and_bounded() {
    let (read, mut write) = UnixStream::pair().unwrap();
    let states = Rc::new(RefCell::new(Vec::new()));
    let observed = states.clone();
    let mut button = UnixButtonInput::new(read, move |state| {
        observed.borrow_mut().push(state);
        Ok(())
    })
    .unwrap();
    assert_eq!(button.drain(1024).unwrap(), 0);
    write.write_all(&[7; 1500]).unwrap();
    assert_eq!(button.drain(1024).unwrap(), 1024);
    assert_eq!(button.drain(1024).unwrap(), 476);
    button.state_changed(ButtonState::Complete).unwrap();
    button.state_changed(ButtonState::Normal).unwrap();
    assert_eq!(
        *states.borrow(),
        [ButtonState::Complete, ButtonState::Normal]
    );
    assert_eq!(button.drain(0).unwrap(), 0);
}

#[test]
fn mib_adapter_delivers_discovery_traps_and_button_notifications() {
    let receiver = DiscoveryEndpoint::bind(addr(), Duration::from_millis(100)).unwrap();
    let sender = DiscoveryEndpoint::bind(addr(), Duration::from_millis(100)).unwrap();
    let source = sender.local_addr().unwrap();
    let (read, mut write) = UnixStream::pair().unwrap();
    let events = Rc::new(RefCell::new(Vec::new()));
    let state_events = events.clone();
    let button = UnixButtonInput::new(read, move |state| {
        state_events.borrow_mut().push(format!("state:{state:?}"));
        Ok(())
    })
    .unwrap();
    let traps = events.clone();
    let hooks = events.clone();
    let packet = native_ssdp_notification(
        "urn:example:device",
        "test-example",
        PacketKind::Alive,
        true,
    )
    .unwrap();
    let mut adapter = IoSystemAdapter::new(
        sender,
        packet,
        receiver.local_addr().unwrap(),
        button,
        move |message: &c4_system::Message| {
            traps.borrow_mut().push(format!("trap:{}", message.mib));
            Ok(())
        },
        move || {
            hooks.borrow_mut().push("identify-hook".into());
            Ok(())
        },
    )
    .unwrap();
    let mut service = SystemService::new("test").unwrap();
    let request = |mib: &str| Request {
        id: 1,
        mib: mib.into(),
        data: "1".into(),
    };
    let result = service
        .handle(&request("c4.tp.ident"), &mut adapter)
        .unwrap();
    assert!(result.effects.iter().all(|effect| effect.succeeded));
    let (received, actual_source) = receiver.receive().unwrap().unwrap();
    assert_eq!(actual_source, source);
    assert_eq!(received.header("X-SDDPIDENTIFY"), Some("TRUE"));
    assert_eq!(*events.borrow(), ["trap:c4.tp.ident", "identify-hook"]);
    service
        .handle(&request("c4.tp.suspend"), &mut adapter)
        .unwrap();
    write.write_all(&[5; 1200]).unwrap();
    let result = service
        .handle(&request("c4.tp.resume"), &mut adapter)
        .unwrap();
    assert_eq!(result.effects[0].bytes_drained, Some(1024));
    assert_eq!(adapter.button_mut().drain(1024).unwrap(), 176);
    assert_eq!(result.button_state, ButtonState::Normal);
}

#[test]
fn failed_discovery_send_still_invokes_identify_hook_and_retains_both_failures() {
    let sender = DiscoveryEndpoint::bind(addr(), Duration::from_millis(10)).unwrap();
    let (read, _) = UnixStream::pair().unwrap();
    let button = UnixButtonInput::new(read, |_| Ok(())).unwrap();
    let calls = Rc::new(RefCell::new(0));
    let hook_calls = calls.clone();
    let packet = native_ssdp_notification(
        "urn:example:device",
        "test-example",
        PacketKind::Alive,
        true,
    )
    .unwrap();
    // Sending an IPv6 destination through the IPv4 socket fails locally.
    let mut adapter = IoSystemAdapter::new(
        sender,
        packet,
        "[::1]:1900".parse().unwrap(),
        button,
        |_: &c4_system::Message| Ok(()),
        move || {
            *hook_calls.borrow_mut() += 1;
            Err(io::Error::other("hook failed"))
        },
    )
    .unwrap();
    let error = adapter.identify_discovery().unwrap_err().to_string();
    assert_eq!(*calls.borrow(), 1);
    assert!(error.contains("discovery send:"));
    assert!(error.contains("identify hook: hook failed"));
}
