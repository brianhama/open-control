# Connecting Composer to Director

Director supports the local XML command connection, TLS application certificate
authentication, project hierarchy loading and basic project/folder editing. The
Composer profile explicitly selects the existing 3.3.3 wire-version metadata.
It initializes a root item in an empty working database, preserving existing
projects on restart. It does not claim complete Composer or driver compatibility.

## Running for a Windows PC

Build the executable from the repository root:

```sh
cargo build --locked -p director
```

Copy `crates/director/examples/composer-service.json` and
`crates/director/examples/composer.json` into a private configuration directory.
Choose a unique UUID and project name in `composer.json`. All paths in the
service configuration are relative to the service JSON file. Keep a deliberate
working copy of any existing project; `working_project` is writable.

The example listens on TCP 5020 and TLS 5021 on the host's interfaces. Supply
these files in that directory before starting:

| File | Purpose |
| --- | --- |
| `server-chain.pem` | TLS server certificate chain accepted by the client |
| `server-key.pem` | Matching unencrypted server private key, mode 0600 or 0400 |
| `transport-client-ca.pem` | Trust for any certificate supplied during the TLS handshake |
| `application-ca.pem` | Trust for Composer's application certificate used to sign the Director challenge |

The two trust stores are separate. By default, a TLS certificate alone does not
authorize project access: a Windows connection must complete `GetAuthChallenge` /
`ValidateAuthResponse` using a trusted application certificate and its private
key. An explicitly pinned, verified TLS leaf can alternatively authorize the
session as described below. Password authentication alone leaves the project locked. See
[`c4-auth`](../c4-auth/README.md) for the implemented signature contract and
credential provisioning. The examples contain no private keys or bypass mode.

```sh
target/debug/director check-config /absolute/path/composer-service.json
target/debug/director serve-config /absolute/path/composer-service.json
```

Start the companion [Broker service](../../broker/README.md) on HTTPS port 443 as well.
Windows Composer queries `/api/v1/director_info` before opening Director's TLS
connection and subsequently requests `/api/v1/localjwt`. The Broker must use the
same controller identity and have explicit client-certificate trust configured
for token issuance.

Connect Composer to this host's LAN IPv4 address. Ensure the host firewall
allows the selected ports from the Windows PC. The default `serve` command
without this configuration still binds only `127.0.0.1:15020`; that endpoint
is not reachable from another computer and its plain TCP project is locked.
The existing root Dockerfile also references packaging files absent from this
checkout, so the commands above use the directly built executable.

Manual IP connection does not require SSDP. To advertise the Director on the
LAN, add this optional object to `composer.json`, replacing the address and
identity with the host's actual values:

```json
"discovery": {
  "interface": "192.0.2.10",
  "usn": "c4:director:replace-with-a-unique-controller-uuid"
}
```

Discovery requires TCP 5020, TLS 5021 and UDP 1900. The address above is a
documentation placeholder. Discovery does not grant authorization.

## Project behavior

With `composer_config`, an empty database receives root item 1, the configured
name/UUID, and a shared item allocator starting at 200. Existing nonempty
projects are left intact. This is an explicit local initialization policy,
separate from the empty database schema.

Authenticated clients can also create root type 1 using `AddItem` with parent
0 and an XML or XML-containing string `data` parameter containing `<itemdata>`
or an `<item>` wrapper.
Root settings and allocator initialization commit together. A second root is
rejected. Types 2, 3 and 4 create sites, buildings and floors, respectively.
Folder creation preserves the `large_image`, `small_image`, and `tag` fields
that desktop Composer sends. The item, metadata and allocator update commit
together; successful `AddItem` returns the new numeric ID. Unknown item data is
rejected rather than silently discarded.

`GetProjectItems`, `GetItem`, `GetMultipleItems`, `GetItemIds`, location settings,
project lock state, save and basic hierarchy edits are implemented. Imported
native-backed devices still have limitations: full device data reads and
creation need their runtime driver support. Event delivery covers `OnItemAdded`
(event 7), variable events 35–38 and an `OnAlive` status notification every ten
seconds while all events are enabled. It is not a complete set of hierarchy or
driver events.

Explicit asynchronous calls execute without a command reply, matching the
reference Broker queue. Sending an extra result for a background call can shift
Composer's synchronous response queue and make project loading fall back to
“New Project.”

## Verification and remaining boundary

The standalone tests do not require controller backups or production keys:

```sh
cargo test -p c4-project --test project_root --test composer --test items --locked
cargo test -p director --test startup --locked
cargo test -p director --test composer_session --locked
cargo test -p c4-protobuf --test manifest --locked
```

The TLS test uses generated transport and application CAs, checks
anonymous/password restrictions, and pipelines certificate authentication,
event enabling and project loading over the server socket.

Some historical regression tests require fixture files absent from this
checkout and cannot run until those inputs are available.

Windows desktop Composer Pro 2026.10.28.801, using OS Management Package 3.3.3,
was exercised on 2026-12-09 against the test Director at `192.168.7.2:5021`
with the companion Broker on HTTPS 443. The desktop loaded the named test
project and its persisted Home site, then created a House building beneath
Home and displayed it immediately. A subsequent disconnect/reconnect reloaded
the complete project → Home → House hierarchy. The database retained both location items
and their icon/tag metadata. Composer logging was restored to INFO after the
single approved DEBUG capture.

This acceptance check covers connection, hierarchy loading, folder creation
and event heartbeat. It does not establish full Composer compatibility. The
test deployment has no Sysman listener on 5800/5810, so those probes still fail
and slow startup. MQTT, full device/driver creation, platform services and the
remaining event set are outside this check. The test project's geographic
location is unset; Composer displays its normal location prompt on opening.

## TLS client certificate authentication

For a Composer client that authenticates with its TLS client certificate instead
of the application challenge, the profile also accepts
`tls_client_certificate_sha256`, an explicit list of lowercase SHA-256 leaf
fingerprints (64 hex characters without colons). Director must first verify the
certificate chain and TLS proof of possession against `transport-client-ca.pem`;
only then can a matching pin authorize the session. Empty/default pins retain
the application-challenge requirement. CA trust alone never enables this path.
Pins are startup configuration: restart Director to apply removal or changes.
