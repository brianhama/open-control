use c4_auth::certificate::{MAX_TRUST_FILE_BYTES, read_trust_file};
use std::fs::File;

#[test]
fn trust_files_reject_directories_empty_and_oversized_inputs() {
    let directory = tempfile::tempdir().unwrap();
    assert!(read_trust_file(directory.path()).is_err());
    let path = directory.path().join("trust.pem");
    File::create(&path).unwrap();
    assert!(read_trust_file(&path).is_err());
    File::create(&path)
        .unwrap()
        .set_len(MAX_TRUST_FILE_BYTES as u64 + 1)
        .unwrap();
    assert!(read_trust_file(&path).is_err());
    std::fs::write(&path, b"exact trust bytes\n").unwrap();
    assert_eq!(read_trust_file(path).unwrap(), b"exact trust bytes\n");
}

#[cfg(unix)]
#[test]
fn a_fifo_without_a_writer_is_rejected_without_waiting() {
    use nix::{sys::stat::Mode, unistd::mkfifo};
    use std::{sync::mpsc, thread, time::Duration};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("trust-fifo");
    mkfifo(&path, Mode::S_IRUSR | Mode::S_IWUSR).unwrap();
    let (send, receive) = mpsc::channel();
    let worker = thread::spawn(move || {
        let _ = send.send(read_trust_file(path));
    });
    assert!(
        receive
            .recv_timeout(Duration::from_secs(2))
            .expect("trust reader waited for a FIFO writer")
            .is_err()
    );
    worker.join().unwrap();
}
