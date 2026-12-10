import {test} from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import net from 'node:net';
import {generateKeyPairSync,sign} from 'node:crypto';
import {handler,versionsFrom} from './server.mjs';
import {requestDirector,commandXml} from './director.mjs';
import {verifyToken,permitted} from './auth.mjs';

const {publicKey,privateKey} = generateKeyPairSync('rsa',{modulusLength:2048});
const config = {common_name:'test-controller',advertise_address:'192.0.2.10'};
const token = (overrides = {}, algorithm = 'RS256') => {
 const header=Buffer.from(JSON.stringify({alg:algorithm})).toString('base64url');
 const payload=Buffer.from(JSON.stringify({CommonName:config.common_name,Permissions:'/director',exp:Date.now()/1000+60,...overrides})).toString('base64url');
 const text=header+'.'+payload;
 return text+'.'+sign('RSA-SHA256',Buffer.from(text),privateKey).toString('base64url');
};
async function listen(t,server) {
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
 t.after(()=>new Promise(resolve=>server.close(resolve)));
 return server.address().port;
}
const query = async (method,params,xml) => {
 if (xml) return `<c4soap name="${method}"><items/></c4soap>`;
 if(method==='GetVersionInfo') return {versions:{version:{'@name':'Director','@version':'3.3.3.660628-res'}}};
 if(method==='GetDirectorInfo') return {directorinfo:{devId:0,name:'Test Project',uuid:'test-uuid'}};
 if(method==='GetProjectVersion') return {data:7};
 throw new Error('unexpected command');
};
async function api(t,fn=query) {
 const server=http.createServer(handler(fn,config,[publicKey],()=>{}));
 const port=await listen(t,server);
 return async (route,options={}) => {
  const response=await fetch(`http://127.0.0.1:${port}${route}`,options);
  const text=await response.text();
  return {status:response.status,body:response.headers.get('content-type').includes('json') ? JSON.parse(text):text};
 };
}

test('version metadata matches Broker dictionary and singleton/list responses',async t=>{
 const request=await api(t);
 const response=await request('/api/v1/director_info');
 assert.equal(response.status,200);
 assert.equal(response.body.directorName,'Test Project');
 assert.equal(response.body.directorUUID,'test-uuid');
 assert.equal(response.body.directorIP,config.advertise_address);
 assert.equal(response.body.versions.Director.version,'3.3.3.660628-res');
 assert.equal((await request('/api/v1/version')).body[0].name,'Director');
 assert.deepEqual((await request('/api/v1/project_version')).body,{project_version:7});
 assert.equal((await request('/api/v1/broker_info')).body.brokerVersion,'0.1.0');
 assert.equal(versionsFrom({versions:{version:[{'@name':'A','@version':'1'},{'@name':'B','@version':'2'}]}}).length,2);
});
test('JWT signature, identity, expiry, algorithm and permission boundaries',()=>{
 assert.ok(verifyToken(token(),[publicKey],config.common_name));
 for(const value of [token({exp:0}),token({nbf:Date.now()/1000+90}),token({CommonName:'another'}),token({},'HS256'),token().slice(0,-5)+'aaaaa','a.b.c'])
  assert.equal(verifyToken(value,[publicKey],config.common_name),null);
 assert.equal(verifyToken(token(),[],config.common_name),null);
 assert.equal(permitted({Permissions:'/director-readonly,'},'/director'),false);
 assert.equal(permitted({Permissions:'/director'},'/director-readonly'),true);
 assert.equal(permitted({Permissions:''},'/director'),false);
});
test('protected routes authenticate before contacting Director',async t=>{
 let count=0;
 const request=await api(t,async(...args)=>{count++;return query(...args);});
 assert.equal((await request('/api/v1/xml')).status,401);
 assert.equal((await request('/api/v1/director_info?JWT=bad')).status,401);
 assert.equal((await request('/api/v1/commands',{method:'PUT',headers:{Authorization:`Bearer ${token({Permissions:'/director-readonly'})}`}})).status,401);
 assert.equal(count,0);
 const headers={Authorization:`Bearer ${token()}`,'Content-Type':'application/json'};
 assert.equal((await request('/api/v1/xml',{headers})).status,200);
 assert.equal((await request('/api/v1/commands',{method:'PUT',headers,body:JSON.stringify({command:'GetItems'})})).status,200);
 assert.equal((await request('/api/v1/commands',{method:'PUT',headers,body:'{}'})).status,400);
 assert.equal((await request('/api/v1/commands',{method:'PUT',headers,body:'{"command":"Ping","async":true}'})).status,501);
});
test('unsupported methods, subscriptions and backend failures are explicit',async t=>{
 const request=await api(t,async()=>{throw new Error('secret backend detail');});
 assert.equal((await request('/api/v1/status')).body.director,'disconnected');
 assert.deepEqual(await request('/api/v1/director_info'),{status:502,body:{error:'Director unavailable or rejected request'}});
 assert.equal((await request('/api/v1/unknown')).status,404);
 assert.equal((await request('/api/v1/version',{method:'POST'})).status,405);
 assert.equal((await request('/api/v1/project_version?SUBSCRIPTIONCLIENT=x')).status,501);
});
test('Director framing handles fragmented response and validates sequence',async t=>{
 let wrong=false;
 const server=net.createServer(socket=>socket.once('data',data=>{
  const body=JSON.parse(data.toString().split('\0')[0]).c4soap;
  const out=JSON.stringify({c4soap:{name:body.name,seq:wrong?'other':body.seq,data:42}})+'\0';
  socket.write(out.slice(0,7)); setImmediate(()=>socket.end(out.slice(7)));
 }));
 const port=await listen(t,server);
 assert.equal((await requestDirector({host:'127.0.0.1',port},'GetProjectVersion')).data,42);
 wrong=true;
 await assert.rejects(requestDirector({host:'127.0.0.1',port},'GetProjectVersion'),/rejected/);
});
test('Director truncation, response limits and absolute timeout fail closed',async t=>{
 for(const mode of ['truncate','large','timeout']) {
  const server=net.createServer(socket=>socket.once('data',()=>{
   if(mode==='truncate') socket.end('{');
   if(mode==='large') socket.end('x'.repeat(256));
  }));
  const port=await listen(t,server);
  await assert.rejects(requestDirector({host:'127.0.0.1',port,max_response_bytes:128,timeout_ms:80},'GetVersionInfo'));
 }
});
test('XML forwarding escapes scalar parameters and rejects invalid command names',()=>{
 assert.match(commandXml('SetName',{name:'a<&"'}),/a&lt;&amp;&quot;/);
 assert.throws(()=>commandXml('Ping"/>',{}));
 assert.throws(()=>commandXml('Ping',{value:{type:'literal',value:'x'}}));
});

test('localjwt uses TLS client proof, not proxy headers; signed token is accepted',async t=>{
 const {mkdtempSync,readFileSync,rmSync}=await import('node:fs');
 const {tmpdir}=await import('node:os');
 const {join}=await import('node:path');
 const {execFileSync}=await import('node:child_process');
 const https=await import('node:https');
 const {loadVerificationKeys}=await import('./auth.mjs');
 const dir=mkdtempSync(join(tmpdir(),'broker-test-'));
 t.after(()=>rmSync(dir,{recursive:true,force:true}));
 const openssl=(...args)=>execFileSync('/usr/bin/openssl',args,{cwd:dir,stdio:'ignore'});
 openssl('req','-sha256','-x509','-newkey','rsa:2048','-nodes','-keyout','ca.key','-out','ca.pem','-days','1','-subj','/CN=localhost','-addext','subjectAltName=DNS:localhost','-addext','basicConstraints=critical,CA:TRUE');
 openssl('req','-sha256','-newkey','rsa:2048','-nodes','-keyout','client.key','-out','client.csr','-subj','/CN=Composer-test');
 openssl('x509','-sha256','-req','-in','client.csr','-CA','ca.pem','-CAkey','ca.key','-CAcreateserial','-out','client.pem','-days','1');
 const read=name=>readFileSync(join(dir,name));
 const ca=read('ca.pem'),key=read('ca.key');
 const server=https.createServer({cert:ca,key,ca,requestCert:true,rejectUnauthorized:false},handler(query,config,loadVerificationKeys(ca.toString()),()=>{},key));
 const port=await listen(t,server);
 const request=(route,options={})=>new Promise((resolve,reject)=>{
  const req=https.request({host:'127.0.0.1',servername:'localhost',port,path:route,ca,method:'POST',...options},res=>{
   let text='';res.on('data',chunk=>text+=chunk);res.on('end',()=>resolve({status:res.statusCode,body:JSON.parse(text)}));
  });req.on('error',reject);req.end();
 });
 assert.equal((await request('/api/v1/localjwt')).status,401);
 assert.equal((await request('/api/v1/localjwt',{headers:{'x-ssl-cert-verify':'SUCCESS','x-ssl-cert-client_s_dn':'spoof'}})).status,401);
 const result=await request('/api/v1/localjwt',{cert:read('client.pem'),key:read('client.key')});
 assert.equal(result.status,200);
 const claims=verifyToken(result.body.token,loadVerificationKeys(ca.toString()),config.common_name);
 assert.equal(claims.UserName,'Composer-test');
 assert.equal(claims.Services,'director,sysman');
 const inspected=await request('/api/v1/localjwt',{method:'GET',headers:{Authorization:`Bearer ${result.body.token}`}});
 assert.equal(inspected.status,200);
 assert.equal(inspected.body.UserName,'Composer-test');
});
