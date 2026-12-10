var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js");
var logger=require.main.require("./logger");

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
   
    logger.silly("MSP - todo getCommands");
    
    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function() {
    var conditionals=[];

    logger.silly("MSP - todo getConditional");
    
    return Promise.resolve(conditionals);
}

//events
exports.getEvents=function(deviceId, eventId) {
    
    var events=[];
    logger.silly("MSP - todo getEvents");
    return Promise.resolve(events);
}
