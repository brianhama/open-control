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
    
    return ph.mergeXMLCommands(deviceId,commands);
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];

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
    
    return ph.mergeXMLEvents(deviceId,events); 
}
