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
    var capabilities=item.capabilities;
    
    var useCoolUI=capabilities.ui_version>1;
    
    if(!useCoolUI) {
        //old ui
        var buttonList=(((capabilities||{}).button_list||{}).keypad||{}).button;
        if (typeof (buttonList) != "undefined"){
            if(!Array.isArray(buttonList)) {
                buttonList = [buttonList];
            }
        }
        else buttonList = [];
        
        var valueSrc=_.map(buttonList,function(row){return {id:row.id,display:row.button_text} })
        commands.push({label:"Press Button", display:"Press Button PARAM:0 on NAME", command: "BUTTON_PRESS", 
            params:[{name: "ButtonID", type:"LIST", values: valueSrc, valueField:"id", valueDisplay:"{display}", valueType:"STRING"}]});
    }
    else {
        //new ui
        var armstates=((capabilities||{}).arm_states||"").split(/,/);
        if(!Array.isArray(armstates)) armstates=[armstates];
        var valueSrc=_.map(armstates,function(row){return {id:row,display:row}});
        
        /*
        {"evtName":"OnCodeItemAdded","idcodeitem":2,"iddevice":80,"idevent":7,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":80,
        "displayname":"Arm Partition  NAME to Away",
        "commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"PARTITION_ARM","params":{"param":
        [{"name":"ArmType","value": {"type":"STRING","static":"Away"}},
        {"name":"UserCode","value":{"type":"STRING","static":""}},
        {"name":"InterfaceID","value":{"type":"STRING","static":"DirectorProgramming"}},
        {"name":"Bypass","value":{"type":"STRING","static":false}}]}}}}
        */
        
        commands.push({label:"Arm", display:"Arm Partition NAME to PARAM:0", command: "PARTITION_ARM", 
            params:[
                {name: "ArmType", type:"LIST", values: valueSrc, valueField:"id", valueDisplay:"{display}", valueType:"STRING"},
                {name: "UserCode", type:"HIDDEN", value:"", valueType:"STRING"},
                {name: "InterfaceID", type:"HIDDEN", value:"DirectorProgramming", valueType:"STRING"},
                {name: "Bypass", type:"HIDDEN", value:"false", valueType:"STRING"}
            ]});
/*
{"evtName":"OnCodeItemAdded","idcodeitem":3,"iddevice":80,"idevent":7,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":80,
"displayname":"Disarm Partition  NAME","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"PARTITION_DISARM","params":{"param":[
    {"name":"UserCode","value":{"type":"STRING","static":""}},
    {"name":"InterfaceID","value":{"type":"STRING","static":"DirectorProgramming"}}]}}}}
*/
        commands.push({label:"Disarm", display:"Disarm Partition  NAME", command: "PARTITION_DISARM", 
            params:[
                {name: "UserCode", type:"HIDDEN", value:"", valueType:"STRING"},
                {name: "InterfaceID", type:"HIDDEN", value:"DirectorProgramming", valueType:"STRING"},
            ]});

//emergency commands:
/*
{"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":90,"idevent":1,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":91,
"displayname":"Trigger Panic Emergency on NAME","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,
"command":"EXECUTE_EMERGENCY","params":{"param":[
    {"name":"EmergencyType","value":{"type":"STRING","static":"Panic"}},
    {"name":"InterfaceID","value":{"type":"STRING","static":"DirectorProgramming"}}]}}}}
*/

        var emergencyList=[];
        if(capabilities.has_fire) emergencyList.push({id:"Fire",display:"Fire"});
        if(capabilities.has_medical) emergencyList.push({id:"Medical",display:"Medical"});
        if(capabilities.has_police) emergencyList.push({id:"Police",display:"Police"});
        if(capabilities.has_panic) emergencyList.push({id:"Panic",display:"Panic"});
        if(capabilities.has_alien_invasion) emergencyList.push({id:"Invasion",display:"Invasion"}); //haha. funny until you need it.
        
        commands.push({label:"Emergency", display:"Trigger PARAM:0 Emergency on NAME", command: "EXECUTE_EMERGENCY", 
            params:[
                {name: "EmergencyType", type:"LIST", values: emergencyList, valueField:"id", valueDisplay:"{display}", valueType:"STRING"},
                {name: "UserCode", type:"HIDDEN", value:"", valueType:"STRING"},
                {name: "InterfaceID", type:"HIDDEN", value:"DirectorProgramming", valueType:"STRING"},
            ]});            
/*
{"evtName":"OnCodeItemAdded","idcodeitem":4,"iddevice":80,"idevent":7,"idparent":0,"idbefore":0,"type":1,"iddevcmdcond":80,
"displayname":"Execute Function Clear Trouble Or Alarm on NAME","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"EXECUTE_FUNCTION","params":{"param":[
    {"name":"InterfaceID","value":{"type":"STRING","static":"DirectorProgramming"}},
    {"name":"Function","value":{"type":"STRING","static":"Clear Trouble Or Alarm"}}]}}}}
*/
        var functions=((capabilities||{}).functions||"").split(/,/);
        if(!Array.isArray(functions)) functions=[functions];
        var valueSrc=_.map(functions,function(row){return {id:row,display:row}});

        commands.push({label:"Execute Function", display:"PARAM:0 on NAME", command: "EXECUTE_FUNCTION", 
            params:[
                {name: "Function", type:"LIST", values: valueSrc, valueField:"id", valueDisplay:"{display}", valueType:"STRING"},
                {name: "InterfaceID", type:"HIDDEN", value:"DirectorProgramming", valueType:"STRING"},
                {name: "Bypass", type:"HIDDEN", value:"false", valueType:"STRING"}
            ]});
        
    }
    
    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];

    conditionals.push(new ph.Conditional("In trouble","If NAME is in a TROUBLE state","IN_TROUBLE","RADIO").toJSON())
    
    return Promise.resolve(conditionals);
}

//conditionals
exports.getLoops=function(deviceId) {
    var loops=[];

    loops.push(new ph.Conditional("In trouble","While NAME is in a TROUBLE state","IN_TROUBLE","RADIO").toJSON())

    return Promise.resolve(loops);
}

//events
exports.getEvents=function(deviceId, eventId) {
    
    var events=[];
    
    var item=director.ItemTableIndexedByDevice[deviceId];
    
    if(!item) return(Promise.resolve(events));
    
    var useCoolUI=item.capabilities.ui_version>1;
    if(!useCoolUI) {
        events.push({name:"Alarm", kind:"RADIO", eventId:3, display:"When NAME is in Alarm"});
        events.push({name:"Alarm Clear", kind:"RADIO", eventId:4, display:"When NAME Alarm is Cleared"});        
        events.push({name:"Disarmed", kind:"RADIO", eventId:6, display:"When NAME has been Disarmed"});        
        events.push({name:"Home", kind:"RADIO", eventId:1, display:"When NAME has been armed to Home"});        
        events.push({name:"Away", kind:"RADIO", eventId:2, display:"When NAME has been armed to Away"});        
        events.push({name:"Trouble", kind:"RADIO", eventId:5, display:"When NAME registers a Trouble condition"});        
    }
    else {
        events.push({name:"Alarm", kind:"RADIO", eventId:3, display:"When NAME is in Alarm"});
        events.push({name:"Alarm Clear", kind:"RADIO", eventId:4, display:"When NAME Alarm is Cleared"});        
        events.push({name:"Disarmed", kind:"RADIO", eventId:6, display:"When NAME has been Disarmed"});        
        events.push({name:"Armed", kind:"RADIO", eventId:7, display:"When NAME has been Armed"});        
        events.push({name:"Partition State Changed", kind:"RADIO", eventId:8, display:"When NAME state changes"});        
        events.push({name:"Arm Failed", kind:"RADIO", eventId:9, display:"When ARM command failed on NAME"});        
        events.push({name:"Disarm Failed", kind:"RADIO", eventId:10, display:"When DISARM command failed on NAME"});        
        events.push({name:"Emergency Triggered", kind:"RADIO", eventId:11, display:"When an emergency is triggered on NAME"});                
    }
   
    return Promise.resolve(events);

}
/*
"capabilities": {
   "arm_states": "Stay,Away",
   "button_A": {
    "type": "xml",
    "visible": true,
    "label": "Button A"
   },
   "button_B": {
    "type": "xml",
    "visible": true,
    "label": "Button B"
   },
   "button_C": {
    "type": "xml",
    "visible": true,
    "label": "Button C"
   },
   "button_D": {
    "type": "xml",
    "visible": true,
    "label": "Button D"
   },
   "can_activate_partitions": false,
   "can_set_time": false,
   "functions": "Clear Trouble Or Alarm",
   "has_fire": false,
   "has_medical": false,
   "has_panic": false,
   "has_police": false,
   "pound_label": "#",
   "star_label": "*",
   "supports_virtual_keypad": true,
   "ui_version": 2
   */