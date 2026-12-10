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
    
    //PARAM:0 is \"SCENE_ID=0\" in composer.
    commands.push({label:"Select Macro",display:"Execute Macro 'PARAM:0'", 
        command: "EXECUTE_MACRO", params: [
            {name:"id",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/agents/macros"}, valueField:"id", valueDisplay:"{name}"
        }]
    });

    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function() {
    var conditionals=[];
    
    return Promise.resolve(conditionals);
}

function getMacros(deviceId) {

    return director.sendDeviceCommandPromise(deviceId,"GET_MACROS", {})
    .then(function(result) {
        var macroList=rh.parser.toJson(result,{sanitize:false, object:true, coerce:true}).c4soap.macros;
        if(macroList && macroList.macro) macroList=macroList.macro;
        if(!macroList) macroList=[];
        if(!Array.isArray(macroList)) macroList=[macroList];
        return Promise.resolve(macroList);
    })
}

//events
exports.getEvents=function(deviceId, eventId) {
    
    var events=[];
        
    return getMacros(deviceId)
    .each(function(macro,i) {
        events.push({name:"When '" + macro.name + "' is executed", kind:"RADIO", 
            eventId: macro.id, display:"Select Macro '" + macro.name + "'"});        
    })
    .then(function(){
        return events;        
    });

}