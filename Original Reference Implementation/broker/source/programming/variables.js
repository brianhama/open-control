var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js");
var sift=require.main.require("sift");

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
    var agentVariables=sift({"deviceid":100001},director.VariablesTable);
    _.each(agentVariables,function(agentVar,key) {
        events.push({name:"When "+agentVar.name+" changes", kind:"RADIO", eventId:agentVar.variableid, display:"When the variable Variables->"+agentVar.name+" changes"});        
    })

    return Promise.resolve(events);    
}
