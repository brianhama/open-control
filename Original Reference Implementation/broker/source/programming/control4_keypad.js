var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js"); //initialized in director.js

var director=null;
var initialized=false;

var dsdc=null;

/*
control4_keypad_kpz-31-w.c4i
control4_keypad_kpz-11-w.c4i
control4_keypad_kpz-61-w.c4i
*/

exports.init=function(pDirector) {
    if(initialized) return;  //ignore init if already loaded and initialized.
    director=pDirector;
    if(!dsdc) dsdc=director.sendDeviceCommandPromise;    
}
/*
{"evtName":"OnCodeItemAdded","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"DO_PUSH","params":{"param":[{"name":"BUTTON_ID","value":{"type":"INTEGER","static":1}}]}}},"displayname":"Press button: 2 on NAME","idbefore":0,"idcodeitem":1,"iddevcmdcond":84,"iddevice":1,"idevent":1,"idparent":0,"type":1}

*/


//commands
exports.getCommands=function(deviceId) {
    var commands=[];

    var item=director.ItemTableIndexedByDevice[deviceId];    
    if(!item) return(Promise.resolve(events));

    //figure out which keypad this is then add the events.
    var capabilities=item.capabilities;
    
    var buttonCount=capabilities.button_count;

    var buttonList=[];
    for(buttonId=0;buttonId<buttonCount;buttonId++) {
        buttonList.push({name:buttonId+1, id:buttonId});
    }

    commands.push({label: "Press Button", display:"Press button: BTN_ID=PARAM:0 button on the NAME", command: "DO_PUSH", 
    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}]});

    commands.push({label: "Release Button", display:"Release button: BTN_ID=PARAM:0 button on the NAME", command: "DO_RELEASE", 
    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}]});

    /*
    {"evtName":"OnCodeItemAdded","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"SET_LED_STATE","params":{"param":[{"name":"STATE","value":{"type":"BOOL","static":false}},{"name":"BUTTON_ID","value":{"type":"INTEGER","static":0}}]}}},"displayname":"Turn LED: 1 OFF on NAME","idbefore":0,"idcodeitem":1,"iddevcmdcond":84,"iddevice":1,"idevent":1,"idparent":0,"type":1}*/
    commands.push({label: "Set LED On", display:"Turn LED: BTN_ID=PARAM:0 ON on NAME", command: "KEYPAD_BUTTON_INFO", 
    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
    { name: "STATE", type: "HIDDEN", value: "true", valueType:"STRING"}]});

    commands.push({label: "Set LED Off", display:"Turn LED: BTN_ID=PARAM:0 OFF on NAME", command: "SET_LED_STATE", 
    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
    { name: "STATE", type: "HIDDEN", value: "false", valueType:"STRING"}]});

/*
{"evtName":"OnCodeItemAdded","commandconditional":{"devicecommand":{"owneridtype":"","owneriditem":-1,"command":"SET_LED_ON","params":{"param":[{"name":"COLOR","value":{"type":"INTEGER","static":808080}},{"name":"BUTTON_ID","value":{"type":"INTEGER","static":0}}]}}},"displayname":"Set LED: 1 on color to Gray on NAME","idbefore":0,"idcodeitem":1,"iddevcmdcond":84,"iddevice":1,"idevent":1,"idparent":0,"type":1}
*/

    commands.push({label: "Set Button LED On color", display:"Set LED: PARAM:0 ON color to PARAM:1 on NAME", command: "SET_LED_ON", 
    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
    { name: "COLOR", type: "HEXCOLOR"}]});

    commands.push({label: "Set Button LED Off color", display:"Set LED: PARAM:0 OFF color to PARAM:1 on NAME", command: "SET_LED_OFF", 
    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
    { name: "COLOR", type: "HEXCOLOR"}]});

    commands.push({label: "Set Button LED Current color", display:"Set LED: PARAM:0 current color to PARAM:1 on NAME", command: "SET_LED_COLOR", 
    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
    { name: "COLOR", type: "HEXCOLOR"}]});

    //all buttons    
    commands.push({label: "Set all LED ON colors", display:"Set all LED on colors to PARAM:0 on NAME", command: "SET_ALL_LED_ON_COLOR", 
    params:[{ name: "COLOR", type: "HEXCOLOR"}]});

    commands.push({label: "Set all LED OFF colors", display:"Set all LED off colors to PARAM:0 on NAME", command: "SET_ALL_LED_OFF_COLOR", 
    params:[{ name: "COLOR", type: "HEXCOLOR"}]});

    commands.push({label: "Set all LED current colors", display:"Set all LED current colors to PARAM:0 on NAME", command: "SET_ALL_LED_COLOR", 
    params:[{ name: "COLOR", type: "HEXCOLOR"}]});

    return ph.mergeXMLCommands(deviceId,commands);
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];

    return ph.mergeXMLConditionals(deviceId,conditionals); 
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
        
    var item=director.ItemTableIndexedByDevice[deviceId];    
    if(!item) return(Promise.resolve(events));

    //figure out which keypad this is then add the events.
    var capabilities=item.capabilities;
    
    var buttonCount=capabilities.button_count;

    addClickEvents=function(events, buttonArray, buttonIndex) {
        buttonIndex.forEach(function(bi) {
            var eventId = 5000 + buttonArray[bi] * 100 + 1;
            events.push({kind:"RADIO", eventId:eventId, display:"When NAME button "+ (bi+1) +" is single-clicked", buttonName: (bi+1).toString(), buttonAction: "single-click"});
            
            eventId = 5000 + buttonArray[bi] * 100 + 2;
            events.push({kind:"RADIO", eventId:eventId, display:"When NAME button "+ (bi+1) +" is double-clicked", buttonName: (bi+1).toString(), buttonAction: "double-click"});

            eventId = 5000 + buttonArray[bi] * 100 + 3;
            events.push({kind:"RADIO", eventId:eventId, display:"When NAME button "+ (bi+1) +" is triple-clicked", buttonName: (bi+1).toString(), buttonAction: "triple-click"});
        })
    }
    
    if( buttonCount==2){
        events.push({kind:"RADIO", eventId:1, display:"When NAME button 1 is pressed", buttonName: "1", buttonAction: "press"}); 
        events.push({kind:"RADIO", eventId:2, display:"When NAME button 1 is released", buttonName: "1", buttonAction: "release"}); 
        
        events.push({kind:"RADIO", eventId:5, display:"When NAME button 2 is pressed", buttonName: "2", buttonAction: "press"}); 
        events.push({kind:"RADIO", eventId:6, display:"When NAME button 2 is released", buttonName: "2", buttonAction: "release"}); 
        addClickEvents(events,[0,2],[0,1]);
    }
    if( buttonCount==3){
        events.push({kind:"RADIO", eventId:1, display:"When NAME button 1 is pressed", buttonName: "1", buttonAction: "press"}); 
        events.push({kind:"RADIO", eventId:2, display:"When NAME button 1 is released", buttonName: "1", buttonAction: "release"}); 
        
        events.push({kind:"RADIO", eventId:3, display:"When NAME button 2 is pressed", buttonName: "2", buttonAction: "press"}); 
        events.push({kind:"RADIO", eventId:4, display:"When NAME button 2 is released", buttonName: "2", buttonAction: "release"}); 
        
        events.push({kind:"RADIO", eventId:5, display:"When NAME button 3 is pressed", buttonName: "3", buttonAction: "press"}); 
        events.push({kind:"RADIO", eventId:6, display:"When NAME button 3 is released", buttonName: "3", buttonAction: "release"});
        addClickEvents(events,[0,1,2],[0,1,2]);
    }
    if( buttonCount==6){
        events.push({kind:"RADIO", eventId:1, display:"When NAME button 1 is pressed", buttonName: "1", buttonAction: "press"}); 
        events.push({kind:"RADIO", eventId:2, display:"When NAME button 1 is released", buttonName: "1", buttonAction: "release"}); 
        
        events.push({kind:"RADIO", eventId:3, display:"When NAME button 2 is pressed", buttonName: "2", buttonAction: "press"}); 
        events.push({kind:"RADIO", eventId:4, display:"When NAME button 2 is released", buttonName: "2", buttonAction: "release"}); 

        events.push({kind:"RADIO", eventId:5, display:"When NAME button 3 is pressed", buttonName: "3", buttonAction: "press"}); 
        events.push({kind:"RADIO", eventId:6, display:"When NAME button 3 is released", buttonName: "3", buttonAction: "release"});

        events.push({kind:"RADIO", eventId:7, display:"When NAME button 4 is pressed", buttonName: "4", buttonAction: "press"}); 
        events.push({kind:"RADIO", eventId:8, display:"When NAME button 4 is released", buttonName: "4", buttonAction: "release"});

        events.push({kind:"RADIO", eventId:9, display:"When NAME button 5 is pressed", buttonName: "5", buttonAction: "press"}); 
        events.push({kind:"RADIO", eventId:10, display:"When NAME button 5 is released", buttonName: "5", buttonAction: "release"});

        events.push({kind:"RADIO", eventId:11, display:"When NAME button 6 is pressed", buttonName: "6", buttonAction: "press"}); 
        events.push({kind:"RADIO", eventId:12, display:"When NAME button 6 is released", buttonName: "6", buttonAction: "release"});

        addClickEvents(events,[0,1,2,3,4,5],[0,1,2,3,4,5]);
    }

    return ph.mergeXMLEvents(deviceId,events); 
}