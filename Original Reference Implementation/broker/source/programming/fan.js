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
exports.getCommands=function(deviceId) {
    
    var commands=[];
    
    var item=director.ItemTableIndexedByDevice[deviceId];
    
    if(!item) return(Promise.resolve(commands));

    commands.push({label: "Fan On", id:0 ,display:"Turn NAME on", command: "ON"});
    commands.push({label: "Fan Off", id:1 ,display:"Turn NAME off", command: "OFF"});
    commands.push({label: "Fan Toggle", id:4 ,display:"Toggle power on NAME", command: "TOGGLE"});
    
    commands.push({label: "Speed Up", id:4 ,display:"Increase speed on NAME", command: "CYCLE_SPEED_UP"});
    commands.push({label: "Speed Down", id:4 ,display:"Decrease speed on NAME", command: "CYCLE_SPEED_DOWN"});
    
    if(item.capabilities.can_reverse)
        commands.push({label: "Set Level", id:2 , display:"Set Level on the NAME to PARAM:0", command: "SET_LEVEL", 
            params:[{ name: "LEVEL", type: "RANGE", low:0, high:100, valueType:"INTEGER"}],
        });

    var speedNames="Off," + item.capabilities.speed_names;  //Have to prepend "Off".  <sigh>
    speedNames=speedNames.split(/,/);
    for (var i = 0; i < speedNames.length; i++) {
        var mode = speedNames[i];
        speedNames[i] = { "value": i, "display": mode };
    }

    if(speedNames && speedNames.length>0) {
        commands.push({
            label: "Set Speed", display: "Set the speed on NAME to PARAM:0", command: "SET_SPEED",
            params: [{ name: "SPEED", type: "LIST", values: speedNames, valueField: "value", valueDisplay: "{display}", valueType: "STRING" }]
        });

        if(item.capabilities.can_set_preset) {
            commands.push({
                label: "Designate Preset", display: "Set the Preset on NAME to PARAM:0", command: "DESIGNATE_PRESET",
                params: [{ name: "PRESET", type: "LIST", values: speedNames, valueField: "value", valueDisplay: "{display}", valueType: "STRING" }]
            });
        }
    }

    if(item.capabilities.can_reverse) {
        commands.push({
            label: "Set Fan Direction", display: "Set fan direction to PARAM:0 on NAME", command: "SET_DIRECTION",
            params: [{ name: "DIRECTION", type: "LIST", values: [{ "display": "Forward", "value": "0" }, { "display": "Reverse", "value": "1" }], valueField: "value", valueDisplay: "{display}", valueType: "STRING" }]
        });

        commands.push({label: "Direction Toggle", id:4 ,display:"Toggle direction on NAME", command: "TOGGLE_DIRECTION"});
    
    }

    return Promise.resolve(commands);
        
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];

    var item=director.ItemTableIndexedByDevice[deviceId];
    
    if(!item) return(Promise.resolve(conditionals));

    conditionals.push(new ph.Conditional("Fan On","If NAME is on","IS_ON","RADIO").toJSON())
    conditionals.push(new ph.Conditional("Fan Off","If NAME is off","IS_OFF","RADIO").toJSON())

    var speedNames="Off," + item.capabilities.speed_names;  //Have to prepend "Off".  <sigh>
    var fanSpeeds = ph.buildValueIdListFromCSV(speedNames);
    for(var i=0;i<fanSpeeds.length;i++) {
        fanSpeeds[i].value=i; //need the integer to be the value.
    }

    conditionals.push(new ph.Conditional("Current Speed is",
        "The fan speed on NAME is PARAM:0", "CURRENT_SPEED")
        .addEqualityConditional()
        .addParam("SPEED", "LIST", "STRING", fanSpeeds).toJSON());

    if(item.capabilities.can_reverse) {
        conditionals.push(new ph.Conditional("Fan Reversed","If NAME is reversed","IS_REVERSED","RADIO").toJSON())
    }
    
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
    
    events.push({ name: "Fan On", kind: "RADIO", eventId: 101, display: "When NAME turns on" });
    events.push({ name: "Fan Off", kind: "RADIO", eventId: 102, display: "When NAME turns off" });
    events.push({ name: "Fan Speed Changed", kind: "RADIO", eventId: 103, display: "When NAME changes fan speed" });

    if(item.capabilities.can_reverse) {
        events.push({ name: "Fan Direction Changed", kind: "RADIO", eventId: 104, display: "When NAME changes fan direction" });
    }

    return Promise.resolve(events);
}

