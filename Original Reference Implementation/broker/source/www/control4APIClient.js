/*
Composer Express client functions for using Control4 API

Copyright 2020 Wirepath Home Systems, LLC. All rights reserved.
*/

/*****************************/
/*!
 * EventEmitter v4.2.9 - git.io/ee
 * Oliver Caldwell
 * MIT license
 * @preserve
 */
(function(){"use strict";function t(){}function i(t,n){for(var e=t.length;e--;)if(t[e].listener===n)return e;return-1}function n(e){return function(){return this[e].apply(this,arguments)}}var e=t.prototype,r=this,s=r.EventEmitter;e.getListeners=function(n){var r,e,t=this._getEvents();if(n instanceof RegExp){r={};for(e in t)t.hasOwnProperty(e)&&n.test(e)&&(r[e]=t[e])}else r=t[n]||(t[n]=[]);return r},e.flattenListeners=function(t){var e,n=[];for(e=0;e<t.length;e+=1)n.push(t[e].listener);return n},e.getListenersAsObject=function(n){var e,t=this.getListeners(n);return t instanceof Array&&(e={},e[n]=t),e||t},e.addListener=function(r,e){var t,n=this.getListenersAsObject(r),s="object"==typeof e;for(t in n)n.hasOwnProperty(t)&&-1===i(n[t],e)&&n[t].push(s?e:{listener:e,once:!1});return this},e.on=n("addListener"),e.addOnceListener=function(e,t){return this.addListener(e,{listener:t,once:!0})},e.once=n("addOnceListener"),e.defineEvent=function(e){return this.getListeners(e),this},e.defineEvents=function(t){for(var e=0;e<t.length;e+=1)this.defineEvent(t[e]);return this},e.removeListener=function(r,s){var n,e,t=this.getListenersAsObject(r);for(e in t)t.hasOwnProperty(e)&&(n=i(t[e],s),-1!==n&&t[e].splice(n,1));return this},e.off=n("removeListener"),e.addListeners=function(e,t){return this.manipulateListeners(!1,e,t)},e.removeListeners=function(e,t){return this.manipulateListeners(!0,e,t)},e.manipulateListeners=function(r,t,i){var e,n,s=r?this.removeListener:this.addListener,o=r?this.removeListeners:this.addListeners;if("object"!=typeof t||t instanceof RegExp)for(e=i.length;e--;)s.call(this,t,i[e]);else for(e in t)t.hasOwnProperty(e)&&(n=t[e])&&("function"==typeof n?s.call(this,e,n):o.call(this,e,n));return this},e.removeEvent=function(e){var t,r=typeof e,n=this._getEvents();if("string"===r)delete n[e];else if(e instanceof RegExp)for(t in n)n.hasOwnProperty(t)&&e.test(t)&&delete n[t];else delete this._events;return this},e.removeAllListeners=n("removeEvent"),e.emitEvent=function(r,o){var e,i,t,s,n=this.getListenersAsObject(r);for(t in n)if(n.hasOwnProperty(t))for(i=n[t].length;i--;)e=n[t][i],e.once===!0&&this.removeListener(r,e.listener),s=e.listener.apply(this,o||[]),s===this._getOnceReturnValue()&&this.removeListener(r,e.listener);return this},e.trigger=n("emitEvent"),e.emit=function(e){var t=Array.prototype.slice.call(arguments,1);return this.emitEvent(e,t)},e.setOnceReturnValue=function(e){return this._onceReturnValue=e,this},e._getOnceReturnValue=function(){return this.hasOwnProperty("_onceReturnValue")?this._onceReturnValue:!0},e._getEvents=function(){return this._events||(this._events={})},t.noConflict=function(){return r.EventEmitter=s,t},"function"==typeof define&&define.amd?define(function(){return t}):"object"==typeof module&&module.exports?module.exports=t:r.EventEmitter=t}).call(this);
/*****************************/

// check if currently connected to a broker
function isBrokerConnected() {
  return ((typeof control4API.apiHost != "undefined") && (control4API.apiHost != null) && 
          (control4API.socket != null) && (control4API.socket != null) && (control4API.socket.connected)
         );
}
var socketIOMD5="";
var socketIOtid;

function parseURL(url) {
    var parser = document.createElement('a'),
        searchObject = {},
        queries, split, i;
    // Let the browser do the work
    parser.href = url;
    // Convert query string to object
    queries = parser.search.replace(/^\?/, '').split('&');
    for( i = 0; i < queries.length; i++ ) {
        split = queries[i].split('=');
        searchObject[split[0]] = split[1];
    }
    return {
        protocol: parser.protocol,
        host: parser.host,
        hostname: parser.hostname,
        port: parser.port,
        pathname: parser.pathname,
        search: parser.search,
        searchObject: searchObject,
        hash: parser.hash
    };
}

//control4APIClient.js
var control4API = (function() {


	var self = new EventEmitter();

	self.clearVars = function() {
		self.clientId = null;
		self.apiHost = null;
		self.apiPort = null;
		self.apiProtocol="https";
		self.socket = null;
		self.apiAuthToken = null;
		self.args=null;
		self.endSubscriptions = {};
		self.restReqId = 0;
		self.multiplex = false;
	}
	self.clearVars();
	self.initCount=0;

	self.init = function(args) {
		self.args=args;
		if (args.apiHost) self.apiHost = args.apiHost;
		if (args.apiPort) self.apiPort = args.apiPort;
		if (args.apiProtocol) self.apiProtocol=args.apiProtocol;
		if (args.apiAuthToken) self.apiAuthToken = args.apiAuthToken;
		if (args.connected) self.connected = args.connected;
		if (args.disconnect) self.disconnect = args.disconnect;
		if (args.reconnecting) self.reconnecting = args.reconnecting;
		if (args.reconnect) self.reconnect = args.reconnect;
		if (args.reconnect_failed) self.reconnect_failed = args.reconnect_failed;
		if (args.initialized) self.initialized = args.initialized;
		if (args.multiplex) self.multiplex=args.multiplex;

		if (args.connectStream) {

			// wait 60 secs for inital connection
			clearTimeout(socketIOtid);
			socketIOtid= setTimeout(function() {
				console.log("Error - couldn't load socket.io - is broker down?");
				self.setDisconnected();
				if(args.onErrorLoading) args.onErrorLoading();
			}, 60000);

			var url="";
			if(self.apiHost)
				url = self.apiProtocol + '://' + self.apiHost + ':' + self.apiPort;
			else
			{
				console.log("Connecting to relative path because this is probably a toy page.", url)
//				console.log("control4API.init(): could not connect... apiHost is null.");
//				return;
			}

			if(!socketIOMD5) {
				socketIOMD5=window.localStorage.getItem("socketIOMD5");
			}

			self.initxhr=$.ajax({
				url: url + '/socket.io/socket.io.js?JWT=' + self.apiAuthToken,
				dataType: 'text',
				ifModified: true,
				beforeSend: function(xhr){
					var sio=window.localStorage.getItem("socketIO");
					if(typeof(sio)=="string" && sio.length>0) {
						console.log("setting If-Modified-Since" + socketIOMD5)
					     //xhr.setRequestHeader("If-Modified-Since",socketIOMD5);
					     xhr.setRequestHeader("If-None-Match",socketIOMD5);
					 }
				   },
			   complete: function(xhr, textStatus){
			      socketIOMD5 = xhr.getResponseHeader('ETag');
			      if(socketIOMD5)
				      window.localStorage.setItem("socketIOMD5", socketIOMD5);
			      console.log("Got socketIOMD5 ", socketIOMD5)
			   },
				timeout: 30000
			}).done(function(script, status, jqXHR) {
				self.initxhr=null;
				if(status=="notmodified") {
					script=window.localStorage.getItem("socketIO");
				}
				else if(status=="success") {
					console.log("Loaded socket.io.js - ", status)
					window.localStorage.setItem("socketIO", script);
				}
				else {
					console.log("Error loading socket.io.js - " , status);
				}

				//socketIOMD5=jqXHR.getResponseHeader("ETag");
				// clear socket.io loading timeout
				clearTimeout(socketIOtid);
				try {
					$.globalEval(script);
				}
				catch(e) {
					self.initCount++;
					console.log("Error evaluating cached script.  Clearing cache.  Please restart app.", e.message);
					window.localStorage.removeItem("socketIO");
					window.localStorage.removeItem("socketIOMD5");
					if(self.initCount==1) {
						console.log("Reinitializing connection.");
						self.init(self.args);
					}
				}
				
				self.initCount=0; //reset
				self.SocketIOprotocol=typeof(io)!="undefined"?io.protocol:-1;

				self.connect();
			}).fail(function(jqXHR, status, errorThrown) {
				self.setDisconnected();
				clearTimeout(socketIOtid);
				window.localStorage.removeItem("socketIO");
				window.localStorage.removeItem("socketIOMD5");
				console.log("Unable to start socket.io, status = " + status);
			});
		}
	}

	self.abortInit=function() {
		if(self.initxhr && self.initxhr.readystate != 4)
			self.initxhr.abort();
	}


	self.connect=function(args) {
		var socket=self.socket;
		if(socket && socket.socket) socket=socket.socket;

		if(socket) {
			if(socket.disconnectSync)
				socket.disconnectSync();
			else
				socket.disconnect();
		}

		if(self.socket) {
			self.socket.removeAllListeners();
			delete self.socket;
			if(typeof(io)!="undefined" && io.sockets) {
				io.sockets={};
			}
		}

		var options = {};
		//if (self.apiProtocol == "https" && typeof(io)!="undefined" && io.version=="0.9.16") {
		if (self.apiProtocol == "https" && self.SocketIOprotocol == 1) {
			options = {'connect timeout': 100};
		}

		options["forceNew"] = true;
		if(self.apiAuthToken)
			options["query"] = "JWT=" + self.apiAuthToken;

		//if(io && io.version=="0.9.16")
		if(self.SocketIOprotocol == 1)
			options["transports"]=["xhr-polling"];
		else
			options["transports"]=["polling","websocket"];
		
		var url;
		if(self.apiHost)
 			url=self.apiProtocol + '://' + self.apiHost + ':' + self.apiPort;

		self.socket = io.connect(url, options);
		self.socket.heartbeatTimeout = 10000;
		self.socket.closeTimeout = 10000;

		if(args && args.afterSocketIOConnect && typeof(args.afterSocketIOConnect)=="function") {
			args.afterSocketIOConnect(self.socket);
		}

		self.socket.on('connecting', function() {
			try {
				if (self.connecting) {
					self.connecting(self.socket);
				}
				self.emit("connecting",self.socket);

			}
			catch (e) {
				console.log("Exception caught in socket.on('connecting'): " + e);
			}
		});

		self.socket.on('connect', function() {
			try {
				var socket=self.socket;
				if(socket.socket) socket=socket.socket;

				//new socket.io
				if(self.socket.io && self.socket.io.engine && self.socket.io.engine.id)
					self.clientId=self.socket.io.engine.id
				else //old socket.io
					self.clientId = self.socket.socket.sessionid;

				if (self.connected) {
					self.connected(socket);
				}
				self.emit("connect",socket);
			}
			catch (e) {
				console.log("Exception caught in socket.on('connect'): " + e);
			}
		});

		self.socket.on('disconnect', function() {
			try {
				self.setDisconnected();
			}
			catch (e) {
				console.log("Exception caught in socket.on('disconnect'): " + e);
			}
		});

		self.socket.on('connect_error', (error) => {
			log("Socket.io connect error: " + error);
			self.emit("error", error);
	  });

		self.socket.on('reconnecting', function() {
			try {
				var socket=self.socket;
				if(socket && socket.socket) socket=socket.socket;

				if (self.reconnecting) {
					self.reconnecting(self.socket);
				}
				self.emit("reconnecting",self.socket);

			}
			catch (e) {
				console.log("Exception caught in socket.on('reconnecting'): " + e);
			}
		});

		self.socket.on('reconnect', function() {
			try {
				var socket=self.socket;
				if(socket.socket) socket=socket.socket;

				//self.clientId = self.socket.socket.sessionid;
				//console.log("Reconnected with clientId ", self.clientId)
				if (self.reconnect) {
					self.reconnect(self.socket);
				}
				self.emit("reconnect",self.socket);

			}
			catch (e) {
				console.log("Exception caught in socket.on('reconnect'): " + e);
				self.emit('error', e);
			}
		});

		self.socket.on('reconnect_failed', function() {
			try {
				var socket=self.socket;
				if(socket.socket) socket=socket.socket;

				if (self.reconnect_failed) {
					self.reconnect_failed(self.socket);
				}
				self.emit("reconnect_failed",self.socket);

			}
			catch (e) {
				console.log("Exception caught in socket.on('reconnect_failed'): " + e);
			}
		});

		self.socket.once('connect', function() {
			try {
				var socket=self.socket;
				if(socket.socket) socket=socket.socket;

				if (self.initialized) {
					self.initialized(self.socket);
				}
				if(args && args.connectOnce && typeof(args.connectOnce)=="function") {
					args.connectOnce(socket);
				}
			}
			catch (e) {
				self.setDisconnected();
				console.log("Exception caught in socket.once('connect'): " + e);
			}
		});
	}

	self.setDisconnected=function() {
		var socket=self.socket;
		if(socket && socket.socket) socket=socket.socket;

		if (self.disconnect) {
			self.disconnect(self.socket);
		}
		self.emit("disconnect",self.socket);
	}

	self.endAllSubscriptions=function() {
		console.log("endAllSubscriptions",self.clientId);
		if(self.socket && self.socket.emit && typeof(self.socket.emit)=="function"){
			self.socket.removeAllListeners(self.clientId);
			self.socket.emit("endAllSubscriptions");
		}

		Object.keys(self.endSubscriptions).forEach(function(key) {
			console.log("Removing subscription ", key);
			if ((self.endSubscriptions[key]) && (typeof(self.endSubscriptions[key])=="function")){
				self.endSubscriptions[key]();
				delete self.endSubscriptions[key];
			}
		});
	}

	//control4ApiClient: control4API.rest({"url":"/api/v1/common_name","body":{},"method":"GET"},function(err,result) {console.log(result);})	
	self.rest = function (command,done,timeout) {
		var reqid = ++self.restReqId;
		timeout = timeout || 30000;
		if(command.method=="GET") {
			var url=parseURL(command.url);
			var query=url.searchObject;
			//stick body data into query.
			var bodyKeys=Object.keys(command.body);
			if(typeof(command.query)=="undefined") command.query={};
			for(var i=0;i<bodyKeys.length;i++) {
				var key=bodyKeys[i]
				var val=command.body[key];
				query[key]=val;
			}

			command.query=query;
			delete command.data;
		}
		var tid;
		if (self.socket && self.socket.emit && typeof (self.socket.emit) == "function") {
			command.reqId = reqid;
			var callback = function (response) {
				clearTimeout(tid);
				if(response.status!=200) {
					done(response.body);
				}
				if(typeof(response.body)=="string" && response.headers["content-type"].indexOf("application/json")!=-1) {
					response.body=JSON.parse(response.body);
				}
				done(null,response.body);
				self.socket.removeListener("rest"+reqid,callback);
			}
			tid = setTimeout(function () {
				done("timeout");
				self.socket.removeListener("rest"+reqid,callback);
			},timeout)
			self.socket.once("rest"+reqid, callback);
			self.socket.emit("rest", command);
		}
	}

	self.manualReconnect = function(callback) {
		console.log("in control4APIClient.manualReconnect");
		var socket=self.socket;
		if(socket && socket.socket) socket=socket.socket;

		if ((typeof socket != "undefined") && (socket != null)) {
			console.log("calling socket.socket.reconnect()");
			try {
/*				if(self.socket)
					self.socket.socket.connect(); */
				self.connect( {
					connectOnce: function() {
						if(callback) {
							console.log("manualreconnect callback")
							callback();
						}
					}
				});
			}
			catch (e) {
				console.log("Exception caught in manualReconnect:" + e);
				if (callback)
					callback(e);
			}
		}
	}

	self.manualDisconnect = function(callback) {
		console.log("in control4APIClient.manualDisconnect");
		var socket=self.socket;
		self.abortInit();
		if(socket && socket.socket) socket=socket.socket;
		if(socket && socket.removeAllListeners) socket.removeAllListeners()

		if ((typeof socket != "undefined") && (socket != null) && (typeof socket.disconnect == "function")) {
			console.log("calling socket.disconnect()");

			try { // kill the client socket
				// force it to stop trying to reconnect //old socket.io
				console.log("Disconnecting socket with protocol", self.SocketIOprotocol)
				if ((typeof socket != "undefined") && (socket != null) && (self.SocketIOprotocol==1)){
					socket.reconnecting=false;
					socket.options.reconnect=false;

					if(socket.disconnectSync) {
						socket.disconnectSync();
					}
				}
				else {
					if(socket.disconnect)
						socket.disconnect();
				}

				for(key in io.sockets)
					delete io.sockets[key];

				// kill kill kill!!
				if(callback)
					socket.once('disconnect', function() {
						console.log("GOTDISCONNECTED");
						callback();
					});
			}
			catch (e) {
				console.log("Exception caught in manualDisconnect: " + e);
			}
		}
//		self.clearVars();
	}

	//just a plain call w/o any subscription args
	self.call = function(args) {
		args.subscribe=false;
		return self.subscribe(args);
	}

	//Subscription id comes back on subscribe otherwise the variables, etc come back;
	//if subscription all data comes back via the socket.
	self.subscribe = function(args) {
		var host = self.apiHost,
			port = self.apiPort,
			protocol=self.apiProtocol,
			authToken=self.apiAuthToken,
			path = args.path,
			type = args.type,
			errorfcn = args.error,
			data = args.data ? args.data : {},
			callback = args.callback,
			started=args.started,
			subscriptionId = "",
			initial = true,
			subscriptionEnded=false,
			timeout = args.timeout ? args.timeout : 60000;

		var multiplex=self.multiplex;
		if(typeof(args.multiplex)!="undefined") multiplex=args.multiplex;
		var endSubscription = function() {};
		var reconnectSubscription = function() {};
		var abortConnection=false;


		if (typeof(args.subscribe) == "undefined") args.subscribe=true; //default to true.
		if (typeof(type) == "undefined") type = "GET";
		if (typeof(errorfcn) == "undefined") errorfcn = function() {};
		if (typeof(started) == "undefined") started=function() { self.emit("started") }

		var url=path; //relateive path support
		if (host) {
			if (port)
				url = protocol + '://' + host + ':' + port + path;
			else
				url = protocol + '://' + host + path;
		}

		if (callback) {
			var sCallback = function(msg) {
				//console.log("Initial: ", initial)
				self.emit("message",msg, initial);
				callback(msg, initial);
				if (initial) initial = false;
			};

			var sErrorFcn=function(err) {
				if(errorfcn) errorfcn(err);
				if(abortConnection) {
					console.log("Aborting connection after error:",JSON.stringify(err));
					endSubscription();
				}
			}

			var getApiData = function() {
				if(args.subscribe) {
					if(!self.clientId) {
						throw new Error("Subscription not initialized.  No clientId received from broker.")
					}
					else {
						data.SubscriptionClient=self.clientId;
					}
				}
				else {
					if (args.clientId) data.SubscriptionClient = args.clientId; //clientId passed in to callapi
				}

				var contentType;
				if(type!="GET" && !multiplex) {
					data=JSON.stringify(data);
					contentType="application/json; charset=utf-8";
				}
				var successFcn=function(msg) {
					//Message either has the data in it, or a subscription ID which is then used to fire up the event channel.
					if (msg.hasOwnProperty("subscriptionId")) {
						subscriptionId = msg.subscriptionId

						self.endSubscriptions[subscriptionId]=endSubscription;

						if(abortConnection) {
							console.log("Aborting connection.")
							//endSubscription();
							return;
						}
						// just in case socket was destroyed before callback returns...
						if ((typeof self.socket != "undefined") && (self.socket != null) && (typeof self.socket.on == "function")) {
							console.log("Adding listener for " + subscriptionId, JSON.stringify(url), JSON.stringify(data));
							self.socket.on(subscriptionId, sCallback);
							self.socket.emit("startSubscription", subscriptionId, started);
						}
						else {
							self.emit("abort");
							abortConnection=true;
							return;
						}
					} else if (callback) callback(msg);
				};

				if(!multiplex)
					$.ajax({
						type: type,
						url: url,
						data: data,
						contentType: contentType,
						beforeSend : function(req) { 
							if (authToken) {
								req.setRequestHeader('Authorization', 'Bearer ' + authToken); 
							};
						},
						timeout: timeout,
						success: successFcn,
						error: sErrorFcn
					});
				else {
					self.rest(
						{
							method: type,
							url: path,
							body: data
						}, 
						function(err,res) {
							if(err) 
								sErrorFcn(err)
							else
								successFcn(res);
						},
						timeout
					);
				}
			};

			if (args.subscribe) {
				reconnectSubscription = function() {
					try {
						//clean up since this is a reconnect.
						self.socket.removeListener(subscriptionId, sCallback);
						self.socket.removeListener('connect', reconnectSubscription); //remove our reconnect listener

						initial = true;
						//update the clientId in the request args.
						//new socket.io
						if(self.socket.io && self.socket.io.engine && self.socket.io.engine.id)
							self.clientId=self.socket.io.engine.id
						else	//old socket.io
							self.clientId = self.socket.socket.sessionid;

						console.log("reconnectSubscription. clientId ", self.clientId);

						getApiData()
					}
					catch (e) {
						console.log("Exception caught in reconnectSubscription");
					}
				}

				endSubscription = function(callback) {
					if(!subscriptionEnded) {

						subscriptionEnded=true;		
						delete self.endSubscriptions[subscriptionId.toString()]
						console.log("Ending subscription", subscriptionId)	

						if(!subscriptionId) {
							//wait for sub to connect then abort.
							abortConnection=true;
							return;
						}
						if(self.socket) {
							self.socket.emit('endSubscription', subscriptionId, callback ); //send a message to server that we are ending this subscription.
							self.socket.removeListener('connect', reconnectSubscription); //remove our reconnect listener
							self.socket.removeListener(subscriptionId, sCallback);
						}
						sCallback=function() {};
						callback=null;
						endSubscription = function() {}; //remove reference to self upon execution.
					}
				};

				try {
					//In the event of a reconnect event from socket.io, reload the apiData.
					if(self.socket)
						self.socket.on('connect', reconnectSubscription);					
				}
				catch (e) {
					console.log("Error caught: socket.io trying to reconnect subscription.");
				}
			}

			getApiData();

		}

		return endSubscription;
	}

	//Simple emitter wrapper to facilitate tests and promises.
	self.subscriptionEmitter = function () {
		var eself = new EventEmitter();
		
		eself.endSubscription=function(){};
		
		var args = Array.prototype.slice.call(arguments);
	
		args[0].callback=function(msg,initial){
			eself.emit("data",msg,initial);
		}
	
		args[0].started=function(){
			eself.emit("started");
		}
	
		args[0].errorfcn=function(err) {
			eself.emit("error",err);
		}
	
		eself.endSubscription=self.subscribe.apply(null,args);
	
		return eself;
	}

	return self;

})();