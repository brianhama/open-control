/*
Broker light_v2 programming business logic.

Copyright 2023 Snap One, LLC. All Rights Reserved.
*/
var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js"); //initialized in director.js
var sift=require.main.require("sift");

var director=null;
var initialized=false;

var dsdc=null;

exports.init=function(pDirector) {
    if(initialized) return;  //ignore init if already loaded and initialized.
    director=pDirector;
    if(!dsdc) dsdc=director.sendDeviceCommandPromise;   
    
    function clearCacheByItem(iddevice) {
        let item=director.Items.projectItems.find({"id":iddevice,"proxy":"light_v2"})
//        let item=director.ItemTableIndexedByDevice[iddevice];
        if(item && Array.isArray(item) && item.length>0) { buttonCache.clear(); }
    }

    director.on("OnBindingEntryRemoved",(outEvt)=>{ clearCacheByItem(outEvt.iddevice) })
    director.on("OnBindingEntryAdded",(outEvt)=>{  clearCacheByItem(outEvt.iddevice) })
    director.on("OnBindingEntryRenamed",(outEvt)=>{  clearCacheByItem(outEvt.iddevice) })
}

var propertiesCache={};

function getKeypadButtons(deviceId) {
    return ph.getProperties(deviceId)
    .then(function(state) {
        propertiesCache[deviceId]=state;
        var buttonList=[];
        var bis=state.BUTTON_LIST_INFO.BUTTON_INFO;
        return bis;
    })
}

var queueAndThrottle = require('../queueAndThrottle.js');
var buttonCache = queueAndThrottle.cacheWithArgs({
	cachedFunction: getKeypadButtons,
	cacheName:"getKeypadButtons",
	cacheTimeout:5000});

//tbd:
//merge .c4i commands/condiitonal/event text w/ that defined in here.
//  Doesn't sem to be a standard mapping of names/template strings.
//  NAME BTN_NAME color equals COLOR
//  NAME level is LOGIC INTEGER% 
//  Ramp to Preset Level on the NAME over TIME STRING
//  Is there a good way to do this?
//
//commands
exports.getCommands=function(deviceId) {
    
    return buttonCache.enqueue(deviceId).then(function(bis) {
        let buttonList=[];
        for(var i in bis) {
            var bi=bis[i];
            buttonList.push({name:bi.NAME, id:bi.BUTTON_ID});
        }

        var commands=[];
        
        var item=director.ItemTableIndexedByDevice[deviceId];
        
        if(!item) return(Promise.resolve(commands));

        if(item.capabilities.on_off) {
            commands.push({label: "Turn On", id:0 ,display:"Turn on the NAME", command: "ON"});
            commands.push({label: "Turn Off", id:1 ,display:"Turn off the NAME", command: "OFF"});
            commands.push({label: "Toggle", id:4 ,display:"Toggle the NAME", command: "TOGGLE"});
        }
        
        if(item.capabilities.set_level)
            commands.push({label: "Set Level", id:2 , display:"Set Level on the NAME to PARAM:0", command: "SET_LEVEL", 
                params:[{ name: "LEVEL", type: "RANGE", low:0, high:100, valueType:"INTEGER"}],
        });

        commands.push({label: "Gets the light level", display:"Get the current light level from the NAME", command: "GET_LIGHT_LEVEL",
        params:[]})

        if(item.capabilities.ramp_level) {
            commands.push({label: "Ramp To Level", id:3, display:"Ramp to Level PARAM:0 on the NAME over PARAM:1 milliseconds", command: "RAMP_TO_LEVEL", 
                params:[
                    { name: "LEVEL", type: "RANGE", low:0, high:100, valueType:"INTEGER"},
                    { name: "TIME", type: "INTEGER" }
                ]
            });
            
            commands.push({label: "Ramp to Preset", id:17, display:"Ramp to Preset Level on the NAME over PARAM:0 milliseconds", command: "RAMP_TO_PRESET", 
                params:[
                    { name: "TIME", type: "INTEGER" }
                ]
            });
        }
        
        if(item.capabilities.has_leds) {

            commands.push({label: "Set all LEDs", id:5, display:"Set the color of all LEDs on the NAME to PARAM:0", command: "SET_ALL_LED", 
                params:[{ name: "COLOR", type: "HEXCOLOR"}]
            });
            
            commands.push({label: "Set Button Color When On", id:6, display:"Set the LED ON color of the PARAM:0 on the NAME to PARAM:1", command: "SET_BUTTON_COLOR", 
                params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name} LED", valueType:"INTEGER"}, { name: "ON_COLOR", type: "HEXCOLOR"}]});
            
            commands.push({label: "Set Button Color When Off", id:7, display:"Set the LED OFF color of the PARAM:0 on the NAME to PARAM:1", command: "SET_BUTTON_COLOR", 
                params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name} LED", valueType:"INTEGER"}, { name: "OFF_COLOR", type: "HEXCOLOR"}]});

            commands.push({label: "Set Button Color", id:8, display:"Set the current LED color of the PARAM:0 on the NAME to PARAM:1", command: "SET_BUTTON_COLOR", 
                params:[{name: "BUTTON_ID", type:"LIST", values: buttonList, valueField:"id", valueDisplay:"{name} LED", valueType:"INTEGER"}, { name: "CURRENT_COLOR", type: "HEXCOLOR"}]});
            
        }
        // Commands below added by QA
        if(item.capabilities.click_rates) {
            commands.push({label: "Sets the preset level", display:"Sets the preset level for the NAME", command: "SET_PRESET_LEVEL",
                params:[{name: "LEVEL", type:"INTEGER"}]})
            commands.push({label: "Sets the click rate up", display:"Sets the click rate up for the NAME", command: "SET_CLICK_RATE_UP",
                params:[{name: "RATE", type:"INTEGER"}]})
            commands.push({label: "Sets the click rate down", display:"Sets the click rate down for the NAME", command: "SET_CLICK_RATE_DOWN",
                params:[{name: "RATE", type:"INTEGER"}]})
        }

        if(item.capabilities.hold_rates) {
            commands.push({label: "Sets the hold rate up", display:"Sets the hold rate up for the NAME", command: "SET_HOLD_RATE_UP",
                params:[{name: "RATE", type:"INTEGER"}]})
            commands.push({label: "Sets the hold rate down", display:"Sets the hold rate down for the NAME", command: "SET_HOLD_RATE_DOWN",
                params:[{name: "RATE", type:"INTEGER"}]})
        }

        if(item.capabilities.cold_start) {
            commands.push({label: "Sets the cold start level", display:"Sets the cold start level for the NAME", command: "SET_COLD_START_LEVEL",
                params:[{name: "LEVEL", type:"INTEGER"}]})
            commands.push({label: "Sets the cold start time", display:"Sets the cold start time for the NAME", command: "SET_COLD_START_TIME",
                params:[{name: "TIME", type:"INTEGER"}]})
        }

        if(item.capabilities.min_max){
            commands.push({label: "Sets the max on level", display:"Sets the max on level for the NAME", command: "SET_MAX_ON_LEVEL",
                params:[{name: "LEVEL", type:"INTEGER"}]})
            commands.push({label: "Sets the min on level", display:"Sets the min on level for the NAME", command: "SET_MIN_ON_LEVEL",
                params:[{name: "LEVEL", type:"INTEGER"}]})
        }

        if(!item.capabilities.hide_proxy_properties) {
            commands.push({label: "Gets the devices properties", display:"Gets the properties for the NAME", command: "GET_PROPERTIES"})
        }
        // End of commands added by QA

        var Buttonactions=[{name:"Press",id:"1"},{name:"Release",id:"0"},{name:"Click",id:"2"},{name:"Double Click",id:"3"},{name:"Triple click",id:"4"}]
        
        //add all the button commands
        commands.push({label: "Send Button Action", id:0, display: "PARAM:0 PARAM:1 button on the NAME", command: "BUTTON_ACTION",
            params:[{name:"ACTION", type: "LIST", values: Buttonactions,  valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"},
                {name: "BUTTON_ID", type: "LIST", values: buttonList, valueField:"id", valueDisplay:"{name}", valueType:"INTEGER"}]})
    
        return commands;
    }) 
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];
    

    conditionals.push(new ph.Conditional("Is On","If NAME is on","LOAD_ON","RADIO").toJSON())
    conditionals.push(new ph.Conditional("Is Off","If NAME is off","LOAD_OFF","RADIO").toJSON())
    
    //{"evtName":"OnCodeItemAdded","idcodeitem":2,"iddevice":548,"idevent":1,"idparent":0,"idbefore":0,"type":2,"iddevcmdcond":787,
    //"displayname":"If NAME level is = 23%","commandconditional":{"deviceconditional":{"owneridtype":"","owneriditem":-1,
    //"name":"IS_LEVEL","conditional":"EQUAL","params":{"param":[{"name":"SETTING","value":{"type":"INTEGER","static":23}}]}}}}
    conditionals.push(new ph.Conditional("Level is",
        "If NAME level is PARAM:0 PARAM:1%", 
        "IS_LEVEL")
        .addComparisonConditional()
        .addParamRanged("SETTING", 0, 100,"INTEGER",1).toJSON());
        
    return buttonCache.enqueue(deviceId).then(function(bis) {
        let buttonList=[];
        for(var i in bis) {
            var bi=bis[i];
            buttonList.push({display:bi.NAME, value:bi.BUTTON_ID});
        }

        conditionals.push(new ph.Conditional("Is Pressed", "If NAME PARAM:0 is pressed", "BUTTON_PRESSED")
            .addParam("BUTTON_ID", "LIST", "INTEGER", buttonList).toJSON());

        conditionals.push(new ph.Conditional("Is Released", "If NAME PARAM:0 is released", "BUTTON_RELEASED")
            .addParam("BUTTON_ID", "LIST", "INTEGER", buttonList).toJSON());

        conditionals.push(new ph.Conditional("LED Color Equals", "If NAME PARAM:0 color equals PARAM:1", "BUTTON_COLOR")
            .addParam("BUTTON_ID", "LIST", "INTEGER", buttonList)
            .addParam("COLOR", "COLOR", "STRING").toJSON());        

        conditionals.push(new ph.Conditional("LED Color Not Equal", "If NAME PARAM:0 color doesn't equal PARAM:1", "BUTTON_NOT_COLOR")
            .addParam("BUTTON_ID", "LIST", "INTEGER", buttonList)
            .addParam("COLOR", "COLOR", "STRING").toJSON());
            
        return Promise.resolve(conditionals);
   });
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


function getItemState(deviceId) {
    var item=director.ItemTableIndexedByDevice[deviceId];

    if(typeof(item.state)!="object") //cache in /items.
        item.state=rh.parser.toJson(_.unescape(_.unescape(item.state)),{object:true}).State;
    return item;
}

var Gen3EventsEnum= [
    "Released",
    "Pressed",
    "Single Tapped",
    "Double Tapped",
    "Triple Tapped" 
    ];

//events
exports.getEvents=function(deviceId, eventId) {
    var BASE_EVENT_NUM = 5000;
    
    var events=[];
    events.push({name:"Level changes", kind:"RADIO", eventId:BASE_EVENT_NUM, display:"When NAME level changes"});
    events.push({name:"Turns On", kind:"RADIO", eventId:BASE_EVENT_NUM + 100, display:"When NAME turns on"});
    events.push({name:"Turns Off", kind:"RADIO", eventId:BASE_EVENT_NUM + 101, display:"When NAME turns off"});
    
    var item=director.ItemTableIndexedByDevice[deviceId];
    if(!item) return Promise.reject("Getting events on an item we dont know about yet");
    var p;
    
    if(deviceId && item.capabilities.has_leds) {
        p=buttonCache.enqueue(deviceId).then(function(bis) {            
            for(var i in bis) {
                var bi=bis[i];
                for(var j in Gen3EventsEnum) {
                    var evt=Gen3EventsEnum[j];
                    var eventNum = BASE_EVENT_NUM + 1 + Number(j) + (Number(i) * 5); // 5 events for buttons
                    events.push({
                        display: "When NAME " + bi.NAME + " is " + evt,
                        kind: "RADIO",
                        eventId: eventNum,
                        buttonName: bi.NAME,
                        buttonAction: evt
                    });
                }    
            }
            return Promise.resolve();            
        })
    }
    else
        p=Promise.resolve();
    
    return Promise.join(p)
    .then(function() {
        
        if(typeof(eventId)!="undefined") {
            events=sift({"eventId":eventId},events);
        }
        
        return Promise.resolve(events);
    });
}
