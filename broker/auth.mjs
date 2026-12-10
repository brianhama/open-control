// Broker's bearer/query JWT and CommonName contract, in
// broker/source/broker.js (authenticateJwt/checkJwt) and routeHelper.js.
import { createPublicKey, verify, sign } from 'node:crypto';

export function issueToken(commonName, username, key, now = Math.floor(Date.now()/1000)) {
  const encode = value => Buffer.from(JSON.stringify(value)).toString('base64url');
  const input = encode({alg:'RS256',typ:'JWT'}) + '.' + encode({
    CommonName:commonName, Services:'director,sysman', UserName:username,
    Permissions:'/sysman,/director', iat:now, exp:now+86400,
  });
  return input + '.' + sign('RSA-SHA256',Buffer.from(input),key).toString('base64url');
}

export function loadVerificationKeys(pem) {
  const certificates = pem.match(/-----BEGIN CERTIFICATE-----[\s\S]*?-----END CERTIFICATE-----/g);
  return (certificates ?? [pem]).map(value => {
    const key = createPublicKey(value);
    if (key.asymmetricKeyType !== 'rsa') throw new Error('JWT trust requires RSA public keys');
    return key;
  });
}

export function verifyToken(token, keys, commonName, now = Date.now() / 1000) {
  try {
    if (typeof token !== 'string' || token.length > 16384) return null;
    const parts = token.split('.');
    if (parts.length !== 3 || parts.some(p => !/^[A-Za-z0-9_-]+$/.test(p))) return null;
    const header = JSON.parse(Buffer.from(parts[0], 'base64url'));
    const claims = JSON.parse(Buffer.from(parts[1], 'base64url'));
    if (header.alg !== 'RS256' || header.crit !== undefined) return null;
    if (!commonName || claims.CommonName !== commonName || typeof claims.Permissions !== 'string') return null;
    if (!Number.isFinite(claims.exp) || now >= claims.exp) return null;
    if (claims.nbf !== undefined && (!Number.isFinite(claims.nbf) || now < claims.nbf)) return null;
    const signed = Buffer.from(parts.slice(0, 2).join('.'));
    if (!keys.some(key => verify('RSA-SHA256', signed, key, Buffer.from(parts[2], 'base64url')))) return null;
    return claims;
  } catch { return null; }
}

export function permitted(claims, permission) {

  return !!claims?.Permissions.split(',').some(p => p.length > 0 && permission.startsWith(p));
}
