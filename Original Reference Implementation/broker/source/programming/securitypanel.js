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
exports.getCommands=function() {
    var commands=[];
    
    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function() {
    var conditionals=[];

    conditionals.push(new ph.Conditional("In trouble","If NAME is in a TROUBLE state","IN_TROUBLE","RADIO").toJSON())
    
    return Promise.resolve(conditionals);
}

//conditionals
exports.getLoops=function() {
    var loops=[];

    loops.push(new ph.Conditional("In trouble","While NAME is in a TROUBLE state","IN_TROUBLE","RADIO").toJSON())
    
    return Promise.resolve(loops);
}

//events
exports.getEvents=function(deviceId, eventId) {
    
    var events=[];

    events.push({name:"Trouble Start", kind:"RADIO", eventId:1, display:"When NAME receives a TROUBLE notification"});
    events.push({name:"Trouble Clear", kind:"RADIO", eventId:2, display:"When NAME clears its TROUBLE status"});
   
    return Promise.resolve(events);

}
