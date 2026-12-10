/*
Broker keypad_proxy programming business logic.

Copyright 2021 Wirepath Home Systems, LLC. All rights reserved.
*/
var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js"); //initialized in director.js
var sift=require.main.require("sift");

var director=null;
var initialized=false;

exports.init=function(pDirector) {
    if(initialized) return;  //ignore init if already loaded and initialized.
    director=pDirector;

    function clearCacheByItem(iddevice) {
        let item=director.Items.projectItems.find({"id":iddevice,"proxy":"keypad_proxy"})
//        let item=director.ItemTableIndexedByDevice[iddevice];
        if(item && Array.isArray(item) && item.length>0) { buttonCache.clear(); }
    }

    director.on("OnBindingEntryRemoved",(outEvt)=>{ clearCacheByItem(outEvt.iddevice) })
    director.on("OnBindingEntryAdded",(outEvt)=>{  clearCacheByItem(outEvt.iddevice) })
    director.on("OnBindingEntryRenamed",(outEvt)=>{  clearCacheByItem(outEvt.iddevice) })
}

//Keep the keypad properties (state) cached- this refreshes whenever getCommands is called i.e when a keypad name is changed.
var propertiesCache={};

function getKeypadButtons(deviceId) {
    return ph.getProperties(deviceId)
    .then(function(state) {
        propertiesCache[deviceId]=state;
        var buttonList=[];
        var bis=state.BUTTON_LIST_INFO.KEYPAD_BUTTON_INFO;

        return bis;
    })
}

var queueAndThrottle = require('../queueAndThrottle.js');
var buttonCache = queueAndThrottle.cacheWithArgs({
	cachedFunction: getKeypadButtons,
	cacheName:"getKeypadButtons",
	cacheTimeout:5000});


//commands
exports.getCommands=function(deviceId) {
    
    var commands=[];

    var item=director.ItemTableIndexedByDevice[deviceId];        
     if(!item) return(Promise.resolve([]));
    var capabilities=item.capabilities;

    return buttonCache.enqueue(deviceId).then(function(bis) {
        let buttonList=[];
        for(var i in bis) {
            var bi=bis[i];
            buttonList.push({name:bi.NAME, id:bi.BUTTON_ID});
        }

        if(capabilities.has_leds) {
            if(capabilities.leds_have_color==true && (typeof( capabilities.fixed_colors)=="undefined" || capabilities.fixed_colors==false)) {
                //add a bunch of LED commands
            
                commands.push({label: "Use On Color", display:"Use the ON color for BTN_ID=PARAMVALUE:0 on NAME", command: "KEYPAD_BUTTON_INFO", 
                    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                    { name: "STATE", type: "HIDDEN", value: "true", valueType:"STRING"}]});

                commands.push({label: "Use Off Color", display:"Use the OFF color for BTN_ID=PARAMVALUE:0 on NAME", command: "KEYPAD_BUTTON_INFO", 
                    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                    { name: "STATE", type: "HIDDEN", value: "false", valueType:"STRING"}]});

                commands.push({label: "Set Button LED when On", id:1, display:"Set the LED ON color of the BTN_ID=PARAMVALUE:0 LED on the NAME to PARAM:1", command: "KEYPAD_BUTTON_COLOR", 
                    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                    { name: "ON_COLOR", type: "HEXCOLOR"}]});

                commands.push({label: "Set Button LED when Off", display:"Set the LED OFF color of the BTN_ID=PARAMVALUE:0 LED on the NAME to PARAM:1", command: "KEYPAD_BUTTON_COLOR", 
                    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                    { name: "OFF_COLOR", type: "HEXCOLOR"}]});
                    
                commands.push({label: "Set Button LED", display:"Set the current LED color of the BTN_ID=PARAMVALUE:0 LED on the NAME to PARAM:1", command: "KEYPAD_BUTTON_COLOR", 
                    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                    { name: "CURRENT_COLOR", type: "HEXCOLOR"}]});
                    
                commands.push({label: "Set all LEDs when On", id:0, display:"Set the LED ON color of all LEDs on the NAME to PARAM:0", command: "KEYPAD_ALL_BUTTON_COLOR", 
                    params:[{ name: "ON_COLOR", type: "HEXCOLOR"}]});

                commands.push({label: "Set all LEDs when Off", display:"Set the LED OFF color of all LEDs on the NAME to PARAM:0", command: "KEYPAD_ALL_BUTTON_COLOR", 
                    params:[{ name: "OFF_COLOR", type: "HEXCOLOR"}]});
                    
                commands.push({label: "Set all LEDs", display:"Set the color on all LEDs on the NAME to PARAM:0", command: "KEYPAD_ALL_BUTTON_COLOR", 
                    params:[{ name: "CURRENT_COLOR", type: "HEXCOLOR"}]});
                    

            }
            else if(capabilities.fixed_colors==true) {
                commands.push({label: "Turn on Button LED", display:"Turn on LED for BTN_ID=PARAMVALUE:0 on NAME", command: "KEYPAD_BUTTON_INFO", 
                    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                    { name: "STATE", type: "HIDDEN", value: "true", valueType:"STRING"}]});

                commands.push({label: "Turn off Button LED", display:"Turn off LED for BTN_ID=PARAMVALUE:0 on NAME", command: "KEYPAD_BUTTON_INFO", 
                    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                    { name: "STATE", type: "HIDDEN", value: "false", valueType:"STRING"}]});

            }
            
        }

        if(capabilities.push_release_support!=false) {
            commands.push({label: "Press Button", display:"Press the BTN_ID=PARAMVALUE:0 button on the NAME", command: "KEYPAD_BUTTON_ACTION", 
                params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                { name: "ACTION", type: "HIDDEN", value:1, valueType:"INTEGER"}]});

            commands.push({label: "Release Button", display:"Release the BTN_ID=PARAMVALUE:0 button on the NAME", command: "KEYPAD_BUTTON_ACTION", 
                params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                { name: "ACTION", type: "HIDDEN", value:0, valueType:"INTEGER"}]});
        }
                
        if(capabilities.click_support) {            
            commands.push({label: "Single Click Button", display:"Single Click the BTN_ID=PARAMVALUE:0 button on the NAME", command: "KEYPAD_BUTTON_ACTION", 
                params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                { name: "ACTION", type: "HIDDEN", value:2, valueType:"INTEGER"}]});
        
            if(capabilities.multi_click_support) {
                commands.push({label: "Double Click Button", display:"Double Click the BTN_ID=PARAMVALUE:0 button on the NAME", command: "KEYPAD_BUTTON_ACTION", 
                    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                    { name: "ACTION", type: "HIDDEN", value:3, valueType:"INTEGER"}]});

                commands.push({label: "Triple Click Button", display:"Triple Click the BTN_ID=PARAMVALUE:0 button on the NAME", command: "KEYPAD_BUTTON_ACTION", 
                    params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}, 
                    { name: "ACTION", type: "HIDDEN", value:4, valueType:"INTEGER"}]});
            }

        }

        return Promise.resolve(commands);
    }) 
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];
    
        return buttonCache.enqueue(deviceId).then(function(bis) {
            let buttonList=[];
            for(var i in bis) {
                var bi=bis[i];
                buttonList.push({name: bi.NAME, id:bi.BUTTON_ID});
            }
    
            conditionals.push(new ph.Conditional("Is Pressed", "If NAME BTN_ID=PARAMVALUE:0 is pressed", "BUTTON_PRESSED")
                .addParam("BUTTON_ID", "LIST", "INTEGER", buttonList, "id", "{name}").toJSON());

            conditionals.push(new ph.Conditional("Is Released", "If NAME BTN_ID=PARAMVALUE:0 is released", "BUTTON_RELEASED")
                .addParam("BUTTON_ID", "LIST", "INTEGER", buttonList, "id", "{name}").toJSON());

            conditionals.push(new ph.Conditional("LED On Color", "If NAME BTN_ID=PARAMVALUE:0 is using its ON color", "BUTTON_USING_ON_COLOR")
                .addParam("BUTTON_ID", "LIST", "INTEGER", buttonList, "id", "{name}").toJSON());

            conditionals.push(new ph.Conditional("LED Off Color", "If NAME BTN_ID=PARAMVALUE:0 is using its OFF color", "BUTTON_USING_OFF_COLOR")
                .addParam("BUTTON_ID", "LIST", "INTEGER", buttonList, "id", "{name}").toJSON());

            conditionals.push(new ph.Conditional("LED Color", "If NAME BTN_ID=PARAMVALUE:0 color equals PARAM:1", "BUTTON_COLOR")
                .addParam("BUTTON_ID", "LIST", "INTEGER", buttonList, "id", "{name}")
                .addParam("COLOR", "COLOR", "STRING").toJSON());

            conditionals.push(new ph.Conditional("LED Color Not", "If NAME BTN_ID=PARAMVALUE:0 color doesn't equal PARAM:1", "BUTTON_NOT_COLOR")
                .addParam("BUTTON_ID", "LIST", "INTEGER", buttonList, "id", "{name}")
                .addParam("COLOR", "COLOR", "STRING").toJSON());

            return conditionals;
        })
}

//<c4soap name="AddCodeItem" session="0" operation="RWX" category="composer" async="False"><param name="iddevice" type="number">26760</param><param name="idevent" type="number">1</param><param name="idparentcodeitem" type="number">0</param><param name="idbeforecodeitem" type="number">0</param><param name="idcreator" type="number">0</param><param name="type" type="number">2</param><param name="idcmdconddevice" type="number">27002</param><param name="displayname" type="string">If NAME BTN_ID=0 color equals White</param><param name="cmdcond" type="string"><deviceconditional owneridtype="device" owneriditem="0"><name>BUTTON_COLOR</name><params><param><name>COLOR</name><value type="STRING"></value>

//loops
exports.getLoops=function(deviceId) {
    return exports.getConditionals(deviceId)
    .then(function(conditionals) {
        _.each(conditionals,function(conditional){
            conditional.display=conditional.display.replace(/^If/,"While");
        })
        return conditionals;
    })}


//from control4_keypad ... old proxy
var evtPressed={0:1,1:3,2:5,3:7,4:9,5:11}
var evtReleased={0:2,1:4,2:6,3:8,4:10,5:12}

//events
exports.getEvents=function(deviceId, eventId) {
    var BASE_EVENT_NUM = 5000;

    var item=director.ItemTableIndexedByDevice[deviceId];
        
    if(item) {
        
        return buttonCache.enqueue(deviceId).then(function(bis) {

            var xmlEvents=item.events;
            var events=[];
            
            for(var i in bis) {
                var bi=bis[i];

                for(var j in xmlEvents) {
                    var xevt=xmlEvents[j];
                    var eventNum = BASE_EVENT_NUM + xevt.id + (100 * bi.BUTTON_ID) ;
                    var desc = xevt.description.replace(/BTN_ID/, bi.NAME);
                    var buttonAction = xevt.description.match(/is (.+)/);
                    if (Array.isArray(buttonAction)) buttonAction = buttonAction[1];
                    events.push({
                        display: desc,
                        kind: "RADIO",
                        eventId: eventNum,
                        buttonName: bi.NAME,
                        buttonAction: buttonAction
                    });
                    
                }                
            }

            if(typeof(eventId)!="undefined") {
                events=sift({"eventId":eventId},events);
            }
            
            return events;

        })                    
    }
}

exports.filterCodeItem=function(codeitem,deviceId) {
    //get the button names for this device.
    var paramMatches = codeitem["display"].match(/BTN_ID=\d+/g);
    if(paramMatches){
        return Promise.resolve()
        .then(function() {
            var state=propertiesCache[deviceId];
            
            var buttonListById={};
            var bis=state.BUTTON_LIST_INFO.KEYPAD_BUTTON_INFO;
            for(var i in bis) {
                var bi=bis[i];
                buttonListById[bi.BUTTON_ID]=bi.NAME;
            }

            //find the instances of BTN_ID=\d+ and replace.
            _.each(paramMatches,function(paramMatch) {
                //console.log(paramMatch);
                var paramId=Number(paramMatch.match(/BTN_ID=(\d+)/)[1]);
                var paramVal=buttonListById[paramId];
                codeitem["display"]=codeitem["display"].replace(paramMatch,paramVal);
            })
            return codeitem["display"];
        })
    }
    else 
        return Promise.resolve(codeitem["display"]);
}
