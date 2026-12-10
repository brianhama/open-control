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
    var item=director.ItemTableIndexedByDevice[deviceId];        
    if(!item) return(Promise.resolve(commands));
    var capabilities=item.capabilities;
    
    //should go into control4_lights_gen3
    commands.push({label: "Set Backlight Color", display:"Set the current backlight color on the NAME to PARAM:0", command: "SET_BACKLIGHT_COLOR", 
        params:[{ name: "COLOR", type: "HEXCOLOR"}]});

    if(item.model!="C4-KC120277") { //from CP lights_gen3 code:  device is not keypad
        commands.push({label: "Set Auto Off Time", display:"Set the auto-off time on NAME to PARAM:0 seconds", command: "SET_AUTO_OFF", 
            params:[{ name: "TIME", type: "RANGE", low:30, high:14400, valueType:"INTEGER"}],
        });

        commands.push({label: "Disable Auto Off", display:"Turn off auto-off functionality on NAME", command: "SET_AUTO_OFF:DISABLE" });

        commands.push({label: "Restart Auto Off Timer", display:"Restart auto-off timer on NAME", command: "RESTART_AUTO_OFF"});
    }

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
    return Promise.resolve(events);
    
}

//handle the special blinds level target commands.
exports.buildCommandConditional = function (cond) {
    var name;
    if(cond.conditional) name = cond.conditional;
    else name=cond.command;

    //special programming commands for gen 3 lightis  "SET_AUTO_OFF:DISABLE"
    var xml="";
    var nameParts=name.split(/:/);
    if(nameParts.length==2) {
        name=nameParts[0];
        var category=nameParts[1];

        if(name=="SET_AUTO_OFF" && category=="DISABLE"){
            cond.params=[{ name: "TIME", type: "INTEGER", value:0}];
        }
        
        ph.formatCmdCondDisplay(cond); //replace PARAM:0 w/ args.

        if(cond.conditional) cond.conditional = name;
        else cond.command=name;
    }   
}