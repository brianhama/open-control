use base64::{Engine, engine::general_purpose::STANDARD};
use c4_crypto::{
    CryptoEncoding::{self, Base64, Hex, Raw},
    CryptoError, CryptoLimits,
    DigestAlgorithm::{self, *},
    compute_hash, compute_hmac, compute_response, compute_response_extended, derive_key,
    random_bytes,
};

fn hex_bytes(text: &str) -> Vec<u8> {
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

#[test]
fn hashes_match_fixed_vectors_in_all_encodings() {
    // Standard "abc" digest vectors; these constants are independent of the
    // OpenSSL backend. The empty SHA-256 vector checks zero-length acceptance.
    for (digest, expected) in [
        (Md5, "900150983cd24fb0d6963f7d28e17f72"),
        (Sha1, "a9993e364706816aba3e25717850c26c9cd0d89d"),
        (
            Sha224,
            "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7",
        ),
        (
            Sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            Sha384,
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7",
        ),
        (
            Sha512,
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
        ),
    ] {
        assert_eq!(
            compute_hash(digest, b"abc", Hex, CryptoLimits::default())
                .unwrap()
                .as_slice(),
            expected.as_bytes()
        );
        let expected = hex_bytes(expected);
        assert_eq!(
            compute_hash(digest, b"abc", Raw, CryptoLimits::default())
                .unwrap()
                .as_slice(),
            expected
        );
        assert_eq!(
            compute_hash(digest, b"abc", Base64, CryptoLimits::default())
                .unwrap()
                .as_slice(),
            STANDARD.encode(expected).as_bytes()
        );
    }
    assert_eq!(
        compute_hash(Sha256, b"", Hex, CryptoLimits::default())
            .unwrap()
            .as_slice(),
        b"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn hmac_matches_rfc_4231_and_rejects_empty_data_or_key() {
    for (digest, expected) in [
        (
            Sha224,
            "896fb1128abbdf196832107cd49df33f47b4b1169912ba4f53684b22",
        ),
        (
            Sha256,
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
        ),
        (
            Sha384,
            "afd03944d84895626b0825f4ab46907f15f9dadbe4101ec682aa034c7cebc59cfaea9ea9076ede7f4af152e8b2fa9cb6",
        ),
        (
            Sha512,
            "87aa7cdea5ef619d4ff0b4241a1d6cb02379f4e2ce4ec2787ad0b30545e17cdedaa833b7d6b8a702038b274eaea3f4e4be9d914eeb61f1702e696c203a126854",
        ),
    ] {
        let key = [0x0b; 20];
        let bytes = hex_bytes(expected);
        assert_eq!(
            compute_hmac(digest, b"Hi There", &key, Hex, CryptoLimits::default())
                .unwrap()
                .as_slice(),
            expected.as_bytes()
        );
        assert_eq!(
            compute_hmac(digest, b"Hi There", &key, Raw, CryptoLimits::default())
                .unwrap()
                .as_slice(),
            bytes
        );
        assert_eq!(
            compute_hmac(digest, b"Hi There", &key, Base64, CryptoLimits::default())
                .unwrap()
                .as_slice(),
            STANDARD.encode(bytes).as_bytes()
        );
    }
    assert_eq!(
        compute_hmac(Sha256, b"data", b"", Raw, CryptoLimits::default()),
        Err(CryptoError::EmptyKey)
    );
    assert_eq!(
        compute_hmac(Sha256, b"", b"key", Raw, CryptoLimits::default()),
        Err(CryptoError::EmptyData)
    );
    // RFC 2202 test case 1 for the two remaining supported legacy digests.
    assert_eq!(
        compute_hmac(Md5, b"Hi There", &[0x0b; 16], Hex, CryptoLimits::default())
            .unwrap()
            .as_slice(),
        b"9294727a3638bb1c13f48ef8158bfc9d"
    );
    assert_eq!(
        compute_hmac(Sha1, b"Hi There", &[0x0b; 20], Hex, CryptoLimits::default())
            .unwrap()
            .as_slice(),
        b"b617318655057264e28bc0b6fb378c8ef146be00"
    );
}

#[test]
fn response_orders_and_binary_fields_match_fixed_vectors() {
    let limits = CryptoLimits::default();
    // RFC 2617 HA1 vector, used here only to check the observed argument order.
    assert_eq!(
        compute_response(
            Md5,
            [b"Mufasa", b"Circle Of Life", b"testrealm@host.com"],
            limits
        )
        .unwrap(),
        "939e7578ed9e3c518a452acee763bce9"
    );
    assert_eq!(
        compute_response_extended(
            Sha256,
            [b"one", b"two", b"three", b"four", b"five", b"six"],
            limits
        )
        .unwrap(),
        "070b41326e8e0aa5917b28f7fa8000d0ab01415a1b586f9384d55cf19a80e10d"
    );
    // These SHA-256 constants were independently generated with Python hashlib.
    assert_eq!(
        compute_response(Sha256, [b"a\0", b"b", b"\xff"], limits).unwrap(),
        "6371903e56b60fe9084bf0f5b4c7391f40ce64b4ab36502b2a1b8dc7a57760b8"
    );
    assert_eq!(
        compute_response(Sha256, [b"", b"", b""], limits).unwrap(),
        "71546855d6279ef70d20909b292c42c2dcb02cd06bde01485da52d13e304ebf4"
    );
}

#[test]
fn derivation_matches_rfc_6070_and_binary_multiblock_vectors() {
    let limits = CryptoLimits::default();
    for (count, output, expected) in [
        (1, 20, "0c60c80f961f0e71f3a9b524af6012062fe037a6"),
        (2, 20, "ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957"),
        (4096, 20, "4b007901b765489abead49d926f721d065a429c1"),
    ] {
        assert_eq!(
            derive_key(Sha1, b"password", b"salt", count, output, Hex, limits)
                .unwrap()
                .as_slice(),
            expected.as_bytes()
        );
    }
    // Python hashlib.pbkdf2_hmac independently supplies these fixed vectors.
    // 33 bytes crosses SHA-1/SHA-256 block boundaries, and is a partial final
    // block for SHA-384/SHA-512. NULs must not terminate data or salt.
    for (digest, expected) in [
        (
            Sha1,
            "56fa6aa75548099dcc37d7f03425e0c37f1c42b2e380c9bcd397764eb05be64aa0",
        ),
        (
            Sha256,
            "89b69d0516f829893c696226650a86878c029ac13ee276509d5ae58b6466a72422",
        ),
        (
            Sha384,
            "a3f00ac8657e095f8e0823d232fc60b397008ad4653182efa5c687a3264cc33681",
        ),
        (
            Sha512,
            "9d9e9c4cd21fe4be24d5b8244c759665f39d98fc12a9ca759bb021db3cfadf3458",
        ),
    ] {
        let bytes = hex_bytes(expected);
        assert_eq!(
            derive_key(digest, b"pass\0word", b"sa\0lt", 4096, 33, Hex, limits)
                .unwrap()
                .as_slice(),
            expected.as_bytes()
        );
        assert_eq!(
            derive_key(digest, b"pass\0word", b"sa\0lt", 4096, 33, Raw, limits)
                .unwrap()
                .as_slice(),
            bytes
        );
        assert_eq!(
            derive_key(digest, b"pass\0word", b"sa\0lt", 4096, 33, Base64, limits)
                .unwrap()
                .as_slice(),
            STANDARD.encode(bytes).as_bytes()
        );
    }
}

#[test]
fn derivation_validates_parameters_and_bounds_before_backend_work() {
    let limits = CryptoLimits::default();
    for (data, salt, iterations, output, error) in [
        (
            b"".as_slice(),
            b"salt".as_slice(),
            1,
            20,
            CryptoError::EmptyData,
        ),
        (b"password", b"", 1, 20, CryptoError::EmptySalt),
        (b"password", b"salt", 0, 20, CryptoError::InvalidIterations),
        (
            b"password",
            b"salt",
            u32::MAX,
            20,
            CryptoError::InvalidIterations,
        ),
        (b"password", b"salt", 1, 0, CryptoError::InvalidOutputLength),
    ] {
        assert_eq!(
            derive_key(Sha1, data, salt, iterations, output, Raw, limits),
            Err(error)
        );
    }
    assert_eq!(
        derive_key(Sha256, b"p", b"s", 1, usize::MAX, Base64, limits),
        Err(CryptoError::ByteLimit)
    );
    let limits = CryptoLimits {
        max_kdf_work: 2,
        max_input_bytes: 2,
        max_output_bytes: 44,
    };
    assert!(derive_key(Sha256, b"p", b"s", 1, 33, Base64, limits).is_ok());
    assert_eq!(
        derive_key(Sha256, b"p", b"s", 2, 33, Base64, limits),
        Err(CryptoError::WorkLimit)
    );
    assert_eq!(
        derive_key(Sha256, b"pp", b"s", 1, 33, Base64, limits),
        Err(CryptoError::ByteLimit)
    );
    assert_eq!(
        derive_key(
            Sha256,
            b"p",
            b"s",
            1,
            34,
            Base64,
            CryptoLimits {
                max_output_bytes: 44,
                ..limits
            }
        ),
        Err(CryptoError::ByteLimit)
    );
}

#[test]
fn aggregate_input_and_encoded_output_limits_include_all_bytes() {
    for (encoding, required) in [(Raw, 32), (Base64, 44), (Hex, 64)] {
        let exact = CryptoLimits {
            max_input_bytes: 3,
            max_output_bytes: required,
            ..CryptoLimits::default()
        };
        assert!(compute_hash(Sha256, b"abc", encoding, exact).is_ok());
        assert_eq!(
            compute_hash(
                Sha256,
                b"abc",
                encoding,
                CryptoLimits {
                    max_output_bytes: required - 1,
                    ..exact
                }
            ),
            Err(CryptoError::ByteLimit)
        );
        assert_eq!(
            compute_hash(Sha256, b"abcd", encoding, exact),
            Err(CryptoError::ByteLimit)
        );
        assert!(compute_hmac(Sha256, b"a", b"bc", encoding, exact).is_ok());
        assert_eq!(
            compute_hmac(Sha256, b"ab", b"cd", encoding, exact),
            Err(CryptoError::ByteLimit)
        );
    }
    let exact = CryptoLimits {
        max_input_bytes: 5,
        max_output_bytes: 64,
        ..CryptoLimits::default()
    };
    assert!(compute_response(Sha256, [b"a", b"b", b"c"], exact).is_ok());
    assert_eq!(
        compute_response(Sha256, [b"aa", b"b", b"c"], exact),
        Err(CryptoError::ByteLimit)
    );
    assert!(compute_response_extended(Sha256, [b""; 6], exact).is_ok());
    assert_eq!(
        compute_response_extended(Sha256, [b"a"; 6], exact),
        Err(CryptoError::ByteLimit)
    );
}

#[test]
fn digest_names_encoding_selectors_and_random_output_are_explicit() {
    for (name, digest) in [
        ("MD5", Md5),
        ("SHA1", Sha1),
        ("sha-224", Sha224),
        ("sHa256", Sha256),
        ("SHA384", Sha384),
        ("sha-512", Sha512),
    ] {
        assert_eq!(DigestAlgorithm::from_name(name).unwrap(), digest);
    }
    for name in ["", "sha3", "SHA256\0", " sha256", "caller-private-value"] {
        assert_eq!(
            DigestAlgorithm::from_name(name),
            Err(CryptoError::UnsupportedDigest)
        );
    }
    assert_eq!(CryptoEncoding::try_from(0), Ok(Raw));
    assert_eq!(CryptoEncoding::try_from(1), Ok(Base64));
    assert_eq!(CryptoEncoding::try_from(2), Ok(Hex));
    assert_eq!(
        CryptoEncoding::try_from(u32::MAX),
        Err(CryptoError::UnsupportedEncoding)
    );
    let limits = CryptoLimits {
        max_output_bytes: 32,
        ..CryptoLimits::default()
    };
    assert_eq!(random_bytes(32, limits).unwrap().len(), 32);
    assert!(random_bytes(0, limits).unwrap().is_empty());
    assert_eq!(random_bytes(33, limits), Err(CryptoError::ByteLimit));
    assert_eq!(
        random_bytes(
            usize::MAX,
            CryptoLimits {
                max_output_bytes: usize::MAX,
                ..limits
            }
        ),
        Err(CryptoError::ByteLimit)
    );
}
