# Broker compatibility service

This is a Node.js implementation of the Broker boundary needed by Windows
Composer, with no npm dependencies. The service runs as one foreground process,
propagates shutdown and lets Docker or the host service manager supervise it.

## Implemented API

| Route | Behavior |
| --- | --- |
| GET `/api/v1/director_info` | Live Director identity and versions keyed by component name |
| GET `/api/v1/version` | Normalized version records |
| GET `/api/v1/project_version` | Live project revision |
| GET `/api/v1/broker_info` | Configured controller identity and actual service version |
| GET `/api/v1/status` | Director connected/disconnected probe |
| POST `/api/v1/localjwt` | RS256 token after verified TLS client certificate |
| GET `/api/v1/localjwt` | Verified token claims |
| GET `/api/v1/xml?DETAIL=0` | JWT-protected GetItems XML response |
| PUT `/api/v1/commands` | JWT-protected synchronous XML command forwarding |

Director values come from the running service, not an invented project snapshot.
The configured `advertise_address` is the address reachable by Composer; it can
differ from the internal `director_host`. Driver filename and MAC are empty
unless explicitly configured. Status is a live reachability probe, not the full
project-cache/loading state machine.

JWTs use Bearer headers or the `JWT` query parameter. Verification
checks RS256 signatures against configured public keys, CommonName, expiry and
not-before. Protected routes reject missing tokens. Generic command forwarding
requires `/director`. `/xml` accepts `/director-readonly`
or `/director`. Anonymous metadata is available, but an explicitly supplied
invalid token is rejected even on a public route.

Local JWT issuance is disabled unless `localjwt_client_ca` is configured. The
TLS listener then requests optional client certificates; only a chain verified
against that explicit CA bundle can obtain a token. Tokens are signed with the
configured server key, expire after 24 hours, and carry the required claim
names. Proxy-supplied identity headers are never trusted. The legacy hardcoded
root password, expired-token fallback, and persistent developer bypass are not
implemented. Use an RSA server key when enabling local JWTs.

## Run

Requires Node 24 or later. All file paths resolve relative to the JSON config.
Copy `example.json` to a private configuration directory, set its real advertised
address and common name, and provide its TLS certificate and private key. Keep
keys outside this source tree and restrict their filesystem permissions.

```sh
node broker/server.mjs /absolute/path/broker.json
```

To enable Composer certificate authentication, add a path to the trusted public
client CA bundle:

```json
"localjwt_client_ca": "broker-client-ca.pem"
```

Additional externally issued JWT keys can be supplied as a PEM public key or
certificate bundle using `jwt_public_keys`. For protected Director commands,
configure the appropriate backend transport and identity separately:

```json
"director_tls": {
  "ca": "director-server-ca.pem",
  "server_name": "director.example.internal"
},
"director_application_identity": {
  "certificate": "broker-application.pem",
  "private_key": "broker-application-key.pem"
}
```

Set `director_port` to 5021 for TLS. The application identity signs Director's
connection-specific challenge; merely obtaining a Broker JWT does not authorize
a separate Director session. Without a backend application identity, Director's
existing access gates remain in force. Plain TCP supports discovery and legacy
reads, not project mutations.

To launch Director and Broker together, use the root [Compose configuration](../compose.yaml)
and copy `compose.example.json` to your private config directory as `broker.json`.
It points Broker at `director:15020` on the shared Compose network. See the
[root setup instructions](../README.md#run-director-and-broker-with-docker-compose).

For a standalone Broker connecting to an existing Director, build independently:

```sh
docker build -t opencontrol-broker:local broker
```

Run with the private config directory mounted read-only and publish container
port 8443 as host port 443 on the intended LAN/VPN interface. Use restart policy
`unless-stopped`, `--read-only`, `--cap-drop ALL`, and
`--security-opt no-new-privileges:true`. The image runs as the `node` user;
the mounted key must be readable by that user. No keys are included in the image.
An included Compose file supplies these options. Set `BROKER_CONFIG_DIR` to
that directory (containing `broker.json`) and `BROKER_BIND_ADDRESS` to the actual
interface address. `BROKER_PORT` defaults to `443`; set it to another host port
if needed. The config must listen on `0.0.0.0:8443` inside the container, as in
`example.json`. From the repository root, run:

```sh
BROKER_CONFIG_DIR=/absolute/path/to/private-config \
BROKER_BIND_ADDRESS=127.0.0.1 \
docker compose -f broker/compose.yaml up -d --build
```

The Compose service maps `host.docker.internal` to the Docker host, matching
the example config on both Docker Desktop and Linux. Set `director_host` and
`director_port` in `broker.json` to the actual reachable Director endpoint.

On Docker Desktop for Mac, publishing 443 on a specific external address requires
Settings → Advanced → Allow privileged port forwarding to external machines.

The service bounds HTTP headers, request bodies, concurrent work, Director
responses and timeouts. It closes Director sockets after each operation and never
automatically retries a command that may have committed. Logs contain method,
route and TLS authorization status and public certificate fingerprint, not credentials or response payloads.

## Verification and limitations

```sh
node --test broker/server.test.mjs
```

Tests exercise HTTP shapes, signed token validation, TLS client authentication,
proxy-header rejection, command scopes, fragmented Director responses, invalid
sequence IDs, truncation, response limits and deadlines. Test identities are
created locally using OpenSSL and removed afterward.

This is not the complete shipped Broker. MQTT, WebSocket/event subscriptions,
cloud account/login flows, identity-agent passwords/PINs, driver/item caches,
Zigbee/platform services, asynchronous commands and system-management operations
are not implemented. Unsupported routes return 404 and subscription/async
requests return 501, rather than reporting fabricated success.

Windows desktop Composer project loading, folder creation and reconnect were
verified with this Broker and the Rust Director on 2026-12-09. The tested scope
and remaining limitations are recorded in the
[Composer connection guide](../crates/director/COMPOSER.md).
