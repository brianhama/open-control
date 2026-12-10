var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js");

var director=null;
var initialized=false;

var dsdc=null;

exports.init=function(pDirector) {
    if(initialized) return;  //ignore init if already loaded and initialized.
    director=pDirector;
    if(!dsdc) dsdc=director.sendDeviceCommandPromise;
}

//commands
exports.getCommands=function(deviceId) {
    var commands=[];
        
    return Promise.resolve(commands);    
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];

    conditionals.push(new ph.Conditional(0,"NAME opened","IS_OPEN","RADIO").toJSON())
    conditionals.push(new ph.Conditional(1,"NAME closed","IS_CLOSED","RADIO").toJSON())

    return ph.mergeXMLConditionals(deviceId,conditionals)
    
//    return Promise.resolve(conditionals);
}

//loops
exports.getLoops=function(deviceId) {
    return exports.getConditionals(deviceId)
    .each(function(conditional) {
        conditional.display=conditional.display.replace(/^If/,"While");
    });
}

//events
exports.getEvents=function(deviceId, eventId) {
    var events=[];
    
    events.push({kind:"RADIO", eventId:1, display:"When the NAME opens"});
    events.push({kind:"RADIO", eventId:2, display:"When the NAME closes"});
    
    return ph.mergeXMLEvents(deviceId,events);
}
