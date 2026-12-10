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
    
    commands.push({id:0, display:"Turn the NAME off", command: "OPEN"});
    commands.push({id:1, display:"Turn the NAME on", command: "CLOSE"});
    commands.push({id:2, display:"Toggle the NAME", command: "TOGGLE"});

    return ph.mergeXMLCommands(deviceId,commands);
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];

    conditionals.push(new ph.Conditional(0,"NAME is opened","IS_OPEN","RADIO").toJSON())
    conditionals.push(new ph.Conditional(1,"NAME is closed","IS_CLOSED","RADIO").toJSON())

    return ph.mergeXMLConditionals(deviceId,conditionals)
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
    
    events.push({kind:"RADIO", eventId:1, display:"When the NAME is opened"});
    events.push({kind:"RADIO", eventId:2, display:"When the NAME is closed"});

    return ph.mergeXMLEvents(deviceId,events); 
}
