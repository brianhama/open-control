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

/*
{"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":526,"idevent":1,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":391,"displayname":"Record 'Info' history for: 'f' with Category: '2' Sub-category: '4' Type: '5'","commandconditional":{"devicecommand":{"owneridtype":"agent","owneriditem":1,"command":"RECORD_HISTORICAL_EVENT","params":{"param":[{"name":"SUBCATEGORY","value":{"type":"STRING","static":4}},{"name":"SEVERITY","value":{"type":"STRING","static":"Info"}},{"name":"TYPE","value":{"type":"STRING","static":5}},{"name":"FULLY_QUALIFIED_NAME","value":{"type":"STRING","static":"f"}},{"name":"CATEGORY","value":{"type":"STRING","static":2}},{"name":"DESCRIPTION","value":{"type":"STRING","static":6}}]}}}
*/
//commands
var severityList=[{name:"Info"},{name:"Warning"},{name:"Critical"}];
exports.getCommands=function() {
    var commands=[];
    
    //PARAM:0 is \"SCENE_ID=0\" in composer.
    commands.push({label:"Record History Event",display:"Record 'PARAM:0' history for: 'PARAM:1' with Category: 'PARAM:2' Sub-category: 'PARAM:3' Type: 'PARAM:4'", 
        command: "RECORD_HISTORICAL_EVENT", params: [
            {name:"SEVERITY", type:"LIST", values: severityList, valueField:"name", valueDisplay:"{name}", valueType:"STRING"},
            {name:"FULLY_QUALIFIED_NAME",type:"STRING", length:80},
            {name:"CATEGORY",type:"STRING", length:80},
            {name:"SUBCATEGORY",type:"STRING", length:80},
            {name:"TYPE",type:"STRING", length:80},
            {name:"DESCRIPTION",type:"STRING",length:240,multiline:true}
        ]
    });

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

    return Promise.resolve(events);
}
