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
    
    var item=director.ItemTableIndexedByDevice[deviceId];
    
    if(!item) return(Promise.resolve(commands));
    
    commands.push({label: "Get State", display:"Get NAME State", command: "GetState"});
    commands.push({label:"Select", display:"Select NAME", command: "Select"}); //room and menu empty from programming.
    
    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];
    return Promise.resolve(conditionals);
}

//loops
exports.getLoops=function(deviceId) {
    return exports.getConditionals(deviceId)
    .then(function(conditionals) {
        _.each(conditionals,function(conditional){
            conditional.display=conditional.display.replace(/^If/,"While");
        })
        return conditionals;
    })}

//events
exports.getEvents=function(deviceId, eventId) {
    
    var events=[];

    var item=director.ItemTableIndexedByDevice[deviceId];
    
    if(!item) return(Promise.resolve(events));
    
    events.push({kind:"RADIO", eventId:1, display:"When NAME is selected"});
       
    return Promise.resolve(events);

}
