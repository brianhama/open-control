var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js"); //initialized in director.js

var director=null;
var initialized=false;

var dsdc=null;

exports.init=function(pDirector) {
    if(initialized) return;  //ignore init if already loaded and initialized.
    director=pDirector;
    if(!dsdc) dsdc=director.sendDeviceCommandPromise;
}

//commands
exports.getCommands=function() {
    var commands=[];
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
    events.push({name:"When Project NAME Loads", kind:"RADIO", eventId:1, display:"When the project NAME is loaded"});
    events.push({name:"When media Scanning starts", kind:"RADIO", eventId:2, display:"When media Scanning starts"});
    events.push({name:"When media Scanning completes", kind:"RADIO", eventId:3, display:"When media Scanning completes"});

    return Promise.resolve(events);    
}
