var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js");

var director=null;
var initialized=false;

var dsdc=null;

/*

var cmds=["ACTIVATE_SCENE","DEACTIVATE_SCENE","TOGGLE_SCENE","GET_SCENE_LIST","GET_SCENE"]

*/

exports.init=function(pDirector) {
    if(initialized) return;  //ignore init if already loaded and initialized.
    director=pDirector;
    if(!dsdc) dsdc=director.sendDeviceCommandPromise;
}

//commands
exports.getCommands=function() {
    var commands=[];
    
    //PARAM:0 is \"SCENE_ID=0\" in composer.
    commands.push({label:"Activate Scene",display:"Activate Scene 'PARAM:0'", 
        command: "ACTIVATE_SCENE", params: [
            {name:"SCENE_ID",type:"LIST", valueType:"INTEGER", 
            "valueSrc": { "method": "GET", "path": "/api/v1/agents/media_scenes"}, valueField:"sceneid", valueDisplay:"{name}"
        }]
    });

    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function() {
    var conditionals=[];
    
    return Promise.resolve(conditionals);
}

function getScenes(deviceId) {

    return director.sendDeviceCommandPromise(deviceId,"GET_SCENE_LIST", {})
    .then(function(result) {
        var sceneList=rh.parser.toJson(result,{sanitize:false, object:true, coerce:true}).c4soap.scenes;
        if(sceneList && sceneList.scene) sceneList=sceneList.scene;
        if(!sceneList) sceneList=[];
        if(!Array.isArray(sceneList)) sceneList=[sceneList];
        return Promise.resolve(sceneList);
    })
}

var EventOffsetIDs={"CHANGE":0,"ACTIVATE":1000,"DEACTIVATE":2000};

//events
exports.getEvents=function(deviceId, eventId) {
    
    var events=[];
        
    return getScenes(deviceId)
    .each(function(scene,i) {
        events.push({name:"When media scene '" + scene.name + "' activates", kind:"RADIO", 
            eventId: EventOffsetIDs.ACTIVATE + scene.sceneid, display:"Media scene '" + scene.name + "' activated."});        
        events.push({name:"When media scene '" + scene.name + "' deactivates", kind:"RADIO", 
            eventId: EventOffsetIDs.DEACTIVATE  + scene.sceneid, display:"Media scene '" + scene.name + "' deactivated."});        
        events.push({name:"When media scene '" + scene.name + "' changes", kind:"RADIO", 
            eventId: EventOffsetIDs.CHANGE + scene.sceneid, display:"Media scene '" + scene.name + "' changed."});        
    })
    .then(function(){
        return events;        
    });

}