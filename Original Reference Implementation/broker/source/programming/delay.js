var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js");

var director=null;
var initialized=false;

var dsdc=null;

//this is the internal "delay agent" - not a real device, but director acts like it.

exports.init=function(pDirector) {
    if(initialized) return;  //ignore init if already loaded and initialized.
    director=pDirector;
    if(!dsdc) dsdc=director.sendDeviceCommandPromise;
}

//commands
exports.getCommands=function() {
    var commands=[];

    commands.push({label: "Break", display:"Break", command: "BREAK"});
    commands.push({label: "Stop", display:"Stop", command: "RETURN"});
    commands.push({label: "Delay", display:"delay PARAM:0 ms", command: "DELAY", 
        params:[{ name: "time", type: "RANGE", low:0, high:2147483647, valueType:"INTEGER"}]
    });

    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function() {
    var conditionals=[];
    return Promise.resolve(conditionals);
}

//events
exports.getEvents=function(deviceId, eventId) {
    var events=[];
    return Promise.resolve(events);    
}
