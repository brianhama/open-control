// Independent Broker compatibility service; see README.md for supported routes.
import https from 'node:https';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { requestDirector, commandXml } from './director.mjs';
import { loadVerificationKeys, verifyToken, permitted, issueToken } from './auth.mjs';
export { queryDirector } from './director.mjs';
export const VERSION = '0.1.0';

export function versionsFrom(response) {
  const rows = response?.versions?.version;
  if (!rows) throw new Error('Missing Director versions');
  return (Array.isArray(rows) ? rows : [rows]).map(row => {
    const value = Object.fromEntries(Object.entries(row).map(([k,v]) => [k.replace(/^@/, ''),v]));
    if (!value.name || !value.version) throw new Error('Invalid Director version');
    return value;
  });
}

export async function directorInfo(query, config) {
  const [identity, version] = await Promise.all([query('GetDirectorInfo'), query('GetVersionInfo')]);
  const info = identity.directorinfo;
  if (!info || typeof info.uuid !== 'string' || typeof info.name !== 'string') throw new Error('Invalid Director identity');
  return {driver:config.driver ?? '', directorDeviceId:info.devId,
    directorIP:config.advertise_address, directorMAC:config.mac_address ?? '',
    directorUUID:info.uuid, directorName:info.name, directorCommonName:config.common_name,
    versions:Object.fromEntries(versionsFrom(version).map(v => [v.name,v]))};
}

const routes = new Map([
  ['/api/v1/director_info','GET'], ['/api/v1/broker_info','GET'],
  ['/api/v1/version','GET'], ['/api/v1/project_version','GET'],
  ['/api/v1/status','GET'], ['/api/v1/xml','GET'], ['/api/v1/commands','PUT'],
  ['/api/v1/localjwt','GET, POST'],
]);
async function readBody(req) {
  if (!/^application\/json(?:;|$)/i.test(req.headers['content-type'] ?? '')) throw Object.assign(new Error('Expected application/json'),{status:415});
  const chunks = []; let size = 0;
  for await (const chunk of req) {
    size += chunk.length;
    if (size > 256*1024) throw Object.assign(new Error('Request too large'),{status:413});
    chunks.push(chunk);
  }
  try {
    const body = JSON.parse(Buffer.concat(chunks));
    if (!body || typeof body !== 'object' || Array.isArray(body)) throw new Error();
    return body;
  } catch { throw Object.assign(new Error('Invalid JSON object'),{status:400}); }
}
export function handler(query, config, keys = [], log = console.error, signingKey = null) {
  let active = 0;
  return async (req, res) => {
    const send = (status, body, type = 'application/json') => {
      if (res.destroyed || res.writableEnded) return;
      const output = type === 'application/json' ? JSON.stringify(body) : body;
      res.writeHead(status, {'Content-Type':type,'Content-Length':Buffer.byteLength(output),
        'Cache-Control':'no-store','X-Content-Type-Options':'nosniff',Connection:'close'});
      res.end(output);
    };
    let url;
    try { url = new URL(req.url,'https://broker.invalid'); }
    catch { return send(400,{error:'Invalid URL'}); }
    const route = url.pathname.replace(/\/$/,'');
    // Log no tokens, query strings, headers, bodies, or Director responses.
    log(`broker ${req.method} ${route.replace(/[^a-zA-Z0-9/_-]/g,'').slice(0,160)}`);
    const method = routes.get(route);
    if (!method) return send(404,{error:'Broker route not implemented'});
    if (!method.split(', ').includes(req.method)) { res.setHeader('Allow',method); return send(405,{error:'Method not allowed'}); }
    const auth = req.headers.authorization;
    if (auth && !auth.startsWith('Bearer ')) return send(401,{error:'Unauthorized'});
    const token = auth?.slice(7) ?? url.searchParams.get('JWT');
    const claims = token ? verifyToken(token,keys,config.common_name) : null;
    if (token !== null && token !== undefined && !claims) return send(401,{error:'Unauthorized',details:'Expired or invalid token'});
    // Generic forwarding can mutate projects, so requires full Director scope.
    const permission = route === '/api/v1/commands' ? '/director' : route === '/api/v1/xml' ? '/director-readonly' : null;
    if (permission && !permitted(claims,permission)) return send(401,{error:'Unauthorized',details:claims ? 'Insufficient permissions' : 'Token required'});
    if (url.searchParams.has('SUBSCRIPTIONCLIENT')) return send(501,{error:'Subscriptions are not implemented'});
    if (active >= 16) return send(503,{error:'Broker busy'});
    active++;
    try {
      switch (route) {
        case '/api/v1/localjwt': {
          if (req.method === 'GET') return claims ? send(200,claims) : send(401,{error:'Unauthorized',details:'Token required'});
          // Ignore proxy identity headers: only this TLS socket can establish
          // certificate authentication. Anonymous discovery remains available.
          const peer = req.socket.getPeerCertificate?.();
          log(`broker localjwt client_certificate=${req.socket.authorized ? 'verified' : 'unverified'} reason=${req.socket.authorizationError ?? 'none'}`);
          if (req.socket.authorized) log(`broker localjwt client_certificate_sha256=${peer.fingerprint256}`);
          if (!signingKey || !req.socket.authorized || !peer?.subject?.CN)
            return send(401,{error:'Unauthorized',details:'Valid client certificate required'});
          return send(200,{token:issueToken(config.common_name,peer.subject.CN,signingKey)});
        }
        case '/api/v1/director_info': return send(200,await directorInfo(query,config));
        case '/api/v1/version': return send(200,versionsFrom(await query('GetVersionInfo')));
        case '/api/v1/project_version': return send(200,{project_version:(await query('GetProjectVersion')).data});
        case '/api/v1/status': {
          try { await query('GetVersionInfo'); return send(200,{director:'connected'}); }
          catch { return send(200,{director:'disconnected'}); }
        }
        case '/api/v1/broker_info': {
          const info = await directorInfo(query,config);
          return send(200,{driver:info.driver,ip:config.advertise_address,macAddr:info.directorMAC,
            commonName:config.common_name,brokerVersion:VERSION,brokerVersionDate:'2026-12-09',
            brokerPlatform:process.platform,systemVersion:info.versions.Director?.version ?? ''});
        }
        case '/api/v1/xml': {
          const detail = url.searchParams.get('DETAIL') ?? '0';
          if (!/^\d{1,10}$/.test(detail) || Number(detail) > 0xffffffff) return send(400,{error:'Invalid DETAIL'});
          return send(200,await query('GetItems',{filter:{type:'number',value:detail}},true),'text/xml');
        }
        case '/api/v1/commands': {
          const body = await readBody(req);
          if (body.async !== undefined && body.async !== false && body.async !== 'False' && body.async !== 'false')
            return send(501,{error:'Asynchronous commands are not implemented'});
          const params = body.tParams ?? body.params ?? {};
          try { commandXml(body.command,params); } catch { return send(400,{error:'Invalid command or parameters'}); }
          return send(200,{status:await query(body.command,params,true)});
        }
      }
    } catch (error) { return send(error.status ?? 502,{error:error.status ? error.message : 'Director unavailable or rejected request'}); }
    finally { active--; }
  };
}

export function loadConfig(filename) {
  const config = JSON.parse(fs.readFileSync(filename,'utf8'));
  const base = path.dirname(path.resolve(filename));
  const read = name => fs.readFileSync(path.resolve(base,name),'utf8');
  for (const field of ['listen','director_host','certificate','private_key','common_name'])
    if (typeof config[field] !== 'string' || !config[field]) throw new Error(`Missing ${field}`);
  for (const field of ['port','director_port'])
    if (!Number.isInteger(config[field]) || config[field] < 1 || config[field] > 65535) throw new Error(`Invalid ${field}`);
  config.advertise_address ??= config.director_host;
  const director = {host:config.director_host,port:config.director_port};
  if (config.director_tls) {
    director.tls = {ca:read(config.director_tls.ca),servername:config.director_tls.server_name,minVersion:'TLSv1.2'};
    if (config.director_tls.certificate) director.tls.cert = read(config.director_tls.certificate);
    if (config.director_tls.private_key) director.tls.key = read(config.director_tls.private_key);
  }
  if (config.director_application_identity) {
    if (!director.tls) throw new Error('Director application identity requires TLS');
    director.application_identity = {cert:read(config.director_application_identity.certificate),key:read(config.director_application_identity.private_key)};
  }
  const certificate = read(config.certificate);
  const key = read(config.private_key);
  const keys = config.jwt_public_keys ? loadVerificationKeys(read(config.jwt_public_keys)) : [];
  const tls = {cert:certificate,key,minVersion:'TLSv1.2',maxHeaderSize:8192};
  if (config.localjwt_client_ca) {
    tls.ca = read(config.localjwt_client_ca);
    tls.requestCert = true;
    // Certificate is optional for public routes. /localjwt checks authorized;
    // a TLS connection alone never grants a token or protected route access.
    tls.rejectUnauthorized = false;
    keys.push(...loadVerificationKeys(certificate));
  }
  return {config,director,keys,tls,signingKey:config.localjwt_client_ca ? key : null};
}
export function createBroker(settings) {
  const {config,director,keys} = settings;
  const server = https.createServer(settings.tls,handler((...args) => requestDirector(director,...args),config,keys,console.error,settings.signingKey));
  server.maxConnections = 32;
  server.requestTimeout = 10000;
  server.headersTimeout = 10000;
  server.setTimeout(10000,socket => socket.destroy());
  server.on('tlsClientError',error => console.error(`broker TLS error: ${error.code ?? 'handshake_failed'}`));
  return server;
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [filename] = process.argv.slice(2);
  if (!filename) throw new Error('Usage: node server.mjs CONFIG.json');
  const settings = loadConfig(filename);
  const server = createBroker(settings);
  server.listen(settings.config.port,settings.config.listen,() => console.error(`Broker listening on ${settings.config.listen}:${settings.config.port}`));
  for (const signal of ['SIGINT','SIGTERM']) process.once(signal,() => {
    server.close(() => process.exit(0));
    setTimeout(() => { server.closeAllConnections(); process.exit(0); },5000).unref();
  });
}
