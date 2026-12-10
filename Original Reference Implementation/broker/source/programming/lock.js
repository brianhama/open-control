var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js"); //initialized in director.js

var director=null;
var initialized=false;

exports.init=function(pDirector) {
    if(initialized) return;  //ignore init if already loaded and initialized.
    director=pDirector;
}

//commands
exports.getCommands=function(deviceId) {
    var commands=[];
    
    commands.push({id:0, display:"Unlock the NAME", command: "UNLOCK"});
    commands.push({id:1, display:"Lock the NAME", command: "LOCK"});
    commands.push({id:2, display:"Toggle the NAME", command: "TOGGLE"});

    return Promise.resolve(ph.mergeXMLCommands(deviceId,commands));
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];

    conditionals.push(new ph.Conditional(0,"NAME is locked","IS_LOCKED","RADIO").toJSON())
    conditionals.push(new ph.Conditional(1,"NAME is unlocked","IS_UNLOCKED","RADIO").toJSON())
    conditionals.push(new ph.Conditional(1,"NAME is fault","IS_FAULT","RADIO").toJSON())
    conditionals.push(new ph.Conditional(1,"NAME is battery normal","IS_BATTERY_NORMAL","RADIO").toJSON())
    conditionals.push(new ph.Conditional(1,"NAME is battery warning","IS_BATTERY_WARNING","RADIO").toJSON())
    conditionals.push(new ph.Conditional(1,"NAME is battery critical","IS_BATTERY_CRITICAL","RADIO").toJSON())

    return Promise.resolve(ph.mergeXMLConditionals(deviceId,conditionals));
}

//loops
exports.getLoops=function(deviceId) {
    return exports.getConditionals(deviceId)
    .each(function(conditional) {
        conditional.display=conditional.display.replace(/^If/,"While");
    });
}

/*
5enum Event_Id
36{
37	Event_LOCKED = 1,
38	Event_UNLOCKED,
39	Event_LOCKED_MANUALLY,
40	Event_UNLOCKED_MANUALLY,
41	Event_LOCKED_PROXY,
42	Event_UNLOCKED_PROXY,
43	Event_FAULT,
44	Event_BATTERY_NORMAL,
45	Event_BATTERY_WARNING,
46	Event_BATTERY_CRITICAL
47};*/

//events

//events
exports.getEvents=function(deviceId, eventId) {
    var events=[];
    
    events.push({kind:"RADIO", eventId:1, name:"Locked", display:"When the NAME locks"});
    events.push({kind:"RADIO", eventId:2, name:"Unlocked", display:"When the NAME unlocks"});

    events.push({kind:"RADIO", eventId:3, name:"Locked Manually", display:"When the NAME is locked manually"});
    events.push({kind:"RADIO", eventId:4, name:"Unlocked Manually", display:"When the NAME is unlocked manually"});

    events.push({kind:"RADIO", eventId:5, name:"Locked by Proxy", display:"When the NAME is locked by proxy"});
    events.push({kind:"RADIO", eventId:6, name:"Unlocked by Proxy", display:"When the NAME is unlocked by proxy"});

    events.push({kind:"RADIO", eventId:7, name:"Fault", display:"When the NAME faults"});

    events.push({kind:"RADIO", eventId:8, name:"Battery Normal", display:"When the NAME battery changes to normal"});
    events.push({kind:"RADIO", eventId:9, name:"Battery Warning", display:"When the NAME battery changes to warning"});
    events.push({kind:"RADIO", eventId:10, name:"Battery Critical", display:"When the NAME battery changes to critical"});

    return Promise.resolve(ph.mergeXMLEvents(deviceId,events));
}
