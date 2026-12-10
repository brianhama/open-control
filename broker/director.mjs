import net from 'node:net';
import tls from 'node:tls';
import { randomUUID, sign } from 'node:crypto';

export function xmlEscape(value) {
  return String(value).replace(/[&<>"']/g, c => ({'&':'&amp;', '<':'&lt;', '>':'&gt;', '"':'&quot;', "'":'&apos;'}[c]));
}

export function commandXml(method, params = {}, seq = randomUUID()) {
  if (typeof method !== 'string' || !/^[A-Za-z][A-Za-z0-9_]*$/.test(method)) throw new Error('Invalid command');
  if (!params || typeof params !== 'object' || Array.isArray(params)) throw new Error('Invalid parameters');
  const parameters = Object.entries(params).map(([name, input]) => {
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) throw new Error('Invalid parameter name');
    let type = typeof input === 'boolean' ? 'bool' : typeof input === 'number' ? 'number' : 'string';
    let value = input;
    if (input && typeof input === 'object') ({ type, value } = input);
    if (!['string', 'bool', 'number', 'int', 'int64', 'uint', 'uint64', 'double', 'XML', 'xml'].includes(type)
      || value === undefined || value === null || typeof value === 'object') throw new Error('Invalid parameter');
    if (type === 'bool') value = value === true || String(value).toLowerCase() === 'true' ? 'True' : 'False';
    // XML parameter fragments are supported.
    // Director parses them; the HTTP caller must hold /director permission.
    const content = type.toLowerCase() === 'xml' ? String(value) : xmlEscape(value);
    if (content.includes('\0')) throw new Error('Invalid parameter');
    return `<param name="${xmlEscape(name)}" type="${type}">${content}</param>`;
  }).join('');
  return `<c4soap name="${method}" seq="${seq}" async="False">${parameters}</c4soap>`;
}

// Each operation owns its connection. A failure is never retried automatically:
// a command may have committed before its response was lost.
export async function requestDirector(config, method, params = {}, rawXml = false) {
  const socket = config.tls
    ? tls.connect({host: config.host, port: config.port, ...config.tls, rejectUnauthorized: true})
    : net.createConnection({host: config.host, port: config.port});
  let pending;
  let buffer = Buffer.alloc(0);
  let failure;
  const fail = error => { failure = error; pending?.reject(error); socket.destroy(); };
  const timer = setTimeout(() => fail(new Error('Director timeout')), config.timeout_ms ?? 5000);
  socket.on('error', fail);
  socket.on('close', () => { clearTimeout(timer); pending?.reject(new Error('Director disconnected')); });
  socket.on('data', chunk => {
    buffer = Buffer.concat([buffer, chunk]);
    if (buffer.length > (config.max_response_bytes ?? 2 * 1024 * 1024)) return fail(new Error('Director response too large'));
    const end = buffer.indexOf(0);
    if (end < 0) return;
    const frame = buffer.subarray(0, end).toString('utf8');
    buffer = buffer.subarray(end + 1);
    if (!pending || buffer.length) return fail(new Error('Unexpected Director frame'));
    const request = pending; pending = undefined; request.resolve(frame);
  });
  const exchange = (command, values = {}, xml = false) => new Promise((resolve, reject) => {
    if (failure) return reject(failure);
    const seq = randomUUID();
    pending = { resolve: frame => {
      try {
        if (xml) {
          if (!frame.startsWith('<c4soap') || !frame.includes(`seq="${seq}"`)) throw new Error('Invalid Director XML response');
          resolve(frame);
        } else {
          const body = JSON.parse(frame).c4soap;
          if (!body || body.seq !== seq || body.name !== command || body.fault || body.fail !== undefined || body['@result'] === false)
            throw new Error('Director rejected request');
          resolve(body);
        }
      } catch (error) { reject(error); }
    }, reject };
    try {
      const payload = xml ? commandXml(command, values, seq) : JSON.stringify({c4soap: {name:command, seq, params: values}});
      socket.write(payload + '\0');
    } catch (error) { pending = undefined; reject(error); }
  });
  try {
    await new Promise((resolve, reject) => {
      socket.once(config.tls ? 'secureConnect' : 'connect', resolve);
      socket.once('error', reject);
      socket.once('close', () => reject(failure ?? new Error('Director disconnected')));
    });
    if (config.application_identity) {
      if (!config.tls) throw new Error('Application authentication requires TLS');
      const challenge = Buffer.from((await exchange('GetAuthChallenge')).challenge, 'base64');
      if (challenge.length !== 32) throw new Error('Invalid Director challenge');
      const response = sign('RSA-SHA256', challenge, config.application_identity.key).toString('base64');
      const result = await exchange('ValidateAuthResponse', {cert:config.application_identity.cert, response});
      if (!Object.hasOwn(result, 'success')) throw new Error('Director authentication failed');
    }
    return await exchange(method, params, rawXml);
  } finally { clearTimeout(timer); socket.destroy(); }
}

export const queryDirector = (host, port, method) => requestDirector({host, port}, method);
