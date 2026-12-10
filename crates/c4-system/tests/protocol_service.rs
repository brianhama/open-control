use c4_system::protocol::DEFAULT_MAX_FRAME_BYTES;
use c4_system::service::RESUME_DRAIN_LIMIT;
use c4_system::*;
use std::io;

fn request(mib: &str, data: &str) -> Request {
    Request {
        id: 0x123ab,
        mib: mib.into(),
        data: data.into(),
    }
}

#[test]
fn literal_native_response_vectors_include_width_mask_case_and_spacing() {
    let response = Message {
        kind: MessageKind::Response,
        id: 0x123ab,
        mib: "c4.tp.setloc".into(),
        data: "\"Kitchen\"".into(),
    };
    assert_eq!(
        response.encode(256).unwrap(),
        b"0r23ab c4.tp.setloc \"Kitchen\"\r\n"
    );
    let trap = Message {
        kind: MessageKind::Trap,
        id: 0,
        mib: "c4.tp.ident".into(),
        data: String::new(),
    };
    assert_eq!(trap.encode(256).unwrap(), b"0t0000 c4.tp.ident \r\n");
    let mut service = SystemService::new("3.3.3.660628-res").unwrap();
    let result = service
        .handle(
            &request("c4.bs.ping", "ignored"),
            &mut RecordingAdapter::default(),
        )
        .unwrap();
    assert_eq!(
        result.response.unwrap().encode(256).unwrap(),
        b"0r23ab c4.bs.ping  \"C4Server Version: 3.3.3.660628-res\"\r\n"
    );
}

#[test]
fn observed_hex_header_and_space_splitting_preserve_data_case_and_quotes() {
    assert_eq!(
        parse_request(b"0g0xAbCd   c4.tp.setloc    \"Front Door\"", 256).unwrap(),
        Request {
            id: 0xabcd,
            mib: "c4.tp.setloc".into(),
            data: "\"Front Door\"".into()
        }
    );
    assert_eq!(
        parse_request(b"0s0000 c4.tp.suspend", 256).unwrap().data,
        ""
    );
    assert_eq!(
        parse_request(b"0XFFFFFFFF c4.bs.gv ", 256).unwrap().id,
        u32::MAX
    );
}

#[test]
fn strict_subset_rejects_overflow_wrappers_controls_invalid_utf8_and_short_mibs() {
    for bytes in [
        b"<RX DATA>0g1 c4.bs.ping".as_slice(),
        b"1g1 c4.bs.ping",
        b"0g c4.bs.ping",
        b"0gGG c4.bs.ping",
        b"0g100000000 c4.bs.ping",
        b"0g1 x",
        b"0g1 c4.bs.ping\0x",
        b"0g1 c4.bs.ping\n",
        b"0g1 c4.bs.ping \xff",
    ] {
        assert!(parse_request(bytes, 256).is_err(), "{bytes:?}");
    }
}

#[test]
fn every_fragment_boundary_and_multiple_frames_follow_crlf() {
    let wire = b"0g1 c4.bs.ping\r\n0g2 c4.bs.gv \r\n";
    let expected = vec![b"0g1 c4.bs.ping".to_vec(), b"0g2 c4.bs.gv ".to_vec()];
    for split in 0..=wire.len() {
        let mut decoder = FrameDecoder::new(128);
        let mut frames = decoder.push(&wire[..split]).unwrap();
        frames.extend(decoder.push(&wire[split..]).unwrap());
        assert_eq!(frames, expected, "split={split}");
        decoder.finish().unwrap();
    }
    let mut decoder = FrameDecoder::new(128);
    let mut frames = Vec::new();
    for byte in wire {
        frames.extend(decoder.push(&[*byte]).unwrap());
    }
    assert_eq!(frames, expected);
}

#[test]
fn exact_payload_bound_and_poisoning_are_explicit() {
    let mut decoder = FrameDecoder::new(3);
    assert_eq!(decoder.push(b"abc\r").unwrap(), Vec::<Vec<u8>>::new());
    assert_eq!(decoder.finish(), Err(ProtocolError::Truncated));
    assert_eq!(decoder.push(b"\n").unwrap(), vec![b"abc".to_vec()]);
    assert_eq!(decoder.push(b"abcd"), Err(ProtocolError::TooLarge(3)));
    assert_eq!(decoder.push(b"\r\n"), Err(ProtocolError::Poisoned));
    for invalid in [b"a\n".as_slice(), b"a\rx", b"a\0"] {
        let mut decoder = FrameDecoder::new(3);
        assert!(decoder.push(invalid).is_err());
        assert_eq!(decoder.finish(), Err(ProtocolError::Poisoned));
    }
}

#[test]
fn encoder_bounds_include_native_header_but_exclude_delimiter() {
    let message = Message {
        kind: MessageKind::Response,
        id: 1,
        mib: "c4.x".into(),
        data: "x".into(),
    };
    assert_eq!(message.encode(13).unwrap(), b"0r0001 c4.x x\r\n");
    assert_eq!(message.encode(12), Err(ProtocolError::TooLarge(12)));
    let injected = Message {
        data: "x\r\n0t0001 c4.x y".into(),
        ..message
    };
    assert_eq!(injected.encode(256), Err(ProtocolError::EmbeddedControl));
}

#[test]
fn identification_traps_then_discovery_without_a_direct_reply() {
    let mut service = SystemService::new("demo").unwrap();
    let mut adapter = RecordingAdapter::default();
    let result = service
        .handle(&request("c4.tp.ident", "1"), &mut adapter)
        .unwrap();
    assert!(result.response.is_none());
    assert_eq!(
        result.traps[0].encode(256).unwrap(),
        b"0t23ab c4.tp.ident 1\r\n"
    );
    assert_eq!(
        adapter.events,
        vec![
            AdapterEvent::BroadcastTrap {
                message: result.traps[0].clone()
            },
            AdapterEvent::IdentifyDiscovery
        ]
    );
    assert!(result.effects.iter().all(|e| e.succeeded));
}

#[test]
fn set_location_traps_and_replies_without_inventing_persistent_storage() {
    let mut service = SystemService::new("demo").unwrap();
    let mut adapter = RecordingAdapter::default();
    let result = service
        .handle(&request("c4.tp.setloc", "Office"), &mut adapter)
        .unwrap();
    assert_eq!(
        result.response.unwrap().encode(256).unwrap(),
        b"0r23ab c4.tp.setloc Office\r\n"
    );
    assert_eq!(
        result.traps[0].encode(256).unwrap(),
        b"0t23ab c4.tp.setloc Office\r\n"
    );
    assert_eq!(adapter.events.len(), 1);
}

#[test]
fn suspension_and_resume_use_bounded_adapter_read_then_reset_state() {
    let mut service = SystemService::new("demo").unwrap();
    let mut adapter = RecordingAdapter::default();
    assert_eq!(
        service
            .handle(&request("c4.tp.suspend", ""), &mut adapter)
            .unwrap()
            .button_state,
        ButtonState::Complete
    );
    let resumed = service
        .handle(&request("c4.tp.resume", ""), &mut adapter)
        .unwrap();
    assert!(resumed.response.is_none());
    assert_eq!(resumed.button_state, ButtonState::Normal);
    assert_eq!(
        adapter.events,
        vec![
            AdapterEvent::ButtonStateChanged {
                state: ButtonState::Complete
            },
            AdapterEvent::DrainButtonInput { max_bytes: 1024 },
            AdapterEvent::ButtonStateChanged {
                state: ButtonState::Normal
            }
        ]
    );
    assert_eq!(resumed.effects[0].bytes_drained, Some(0));
}

struct FailingAdapter {
    identifies: usize,
    drain: usize,
}
impl SystemAdapter for FailingAdapter {
    fn broadcast_trap(&mut self, _: &Message) -> io::Result<()> {
        Err(io::Error::other("broadcast failed"))
    }
    fn identify_discovery(&mut self) -> io::Result<()> {
        self.identifies += 1;
        Ok(())
    }
    fn drain_button_input(&mut self, max: usize) -> io::Result<usize> {
        assert_eq!(max, RESUME_DRAIN_LIMIT);
        Ok(self.drain)
    }
    fn button_state_changed(&mut self, _: ButtonState) -> io::Result<()> {
        Ok(())
    }
}
#[test]
fn failed_effects_do_not_suppress_following_native_logical_actions() {
    let mut service = SystemService::new("demo").unwrap();
    let mut adapter = FailingAdapter {
        identifies: 0,
        drain: 1025,
    };
    let ident = service
        .handle(&request("c4.tp.ident", ""), &mut adapter)
        .unwrap();
    assert!(!ident.effects[0].succeeded);
    assert_eq!(adapter.identifies, 1);
    service
        .handle(&request("c4.tp.suspend", ""), &mut adapter)
        .unwrap();
    let resumed = service
        .handle(&request("c4.tp.resume", ""), &mut adapter)
        .unwrap();
    assert!(!resumed.effects[0].succeeded);
    assert_eq!(service.button_state(), ButtonState::Normal);
}

#[test]
fn unknown_mibs_reply_with_native_error_and_invalid_requests_have_no_effects() {
    let mut service = SystemService::with_limit("demo", 64).unwrap();
    let mut adapter = RecordingAdapter::default();
    let unknown = service
        .handle(&request("c4.unknown", ""), &mut adapter)
        .unwrap();
    assert_eq!(
        unknown.response.unwrap().encode(64).unwrap(),
        b"0r23ab c4.unknown error\r\n"
    );
    assert!(unknown.traps.is_empty());
    assert!(unknown.effects.is_empty());
    assert!(
        service
            .handle(&request("c4.tp.ident", &"x".repeat(65)), &mut adapter)
            .is_err()
    );
    assert!(
        service
            .handle(&request("c4.tp.ident", "x\n"), &mut adapter)
            .is_err()
    );
    assert!(adapter.events.is_empty());
    assert_eq!(service.button_state(), ButtonState::Normal);
    assert!(SystemService::new("x\"\r\n").is_err());
}

#[test]
fn recording_adapter_is_bounded_and_supported_names_are_complete() {
    let mut service = SystemService::with_limit("demo", DEFAULT_MAX_FRAME_BYTES).unwrap();
    let mut adapter = RecordingAdapter::new(1);
    for mib in SUPPORTED_MIBS {
        service.handle(&request(mib, ""), &mut adapter).unwrap();
    }
    assert_eq!(SUPPORTED_MIBS.len(), 6);
    assert_eq!(adapter.events.len(), 1);
    assert!(adapter.dropped_events > 0);
}
