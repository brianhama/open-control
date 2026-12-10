var _=require("lodash");
var Promise=require("bluebird");
var rh=require.main.require("./routeHelper.js");
var ph=require.main.require("./programmingHelper.js"); //initialized in director.js
var sift=require.main.require("sift");

var director=null;
var initialized=false;

var dsdc=null;

/*
tbd: loops
*/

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

    if(item.capabilities.on_off) {
        commands.push({label: "Turn On", display:"Turn on the NAME", command: "ON"});
        commands.push({label: "Turn Off", display:"Turn off the NAME", command: "OFF"});
    }
    commands.push({label: "Toggle", display:"Toggle the NAME", command: "TOGGLE"});
    
    if(item.capabilities.set_level)
        commands.push({label:"Set Level", display:"Set Level on the NAME to PARAM:0", command: "SET_LEVEL", 
            params:[{ name: "LEVEL", type: "RANGE", low:0, high:100, valueType:"INTEGER"}]
        });

    if(item.capabilities.ramp_level) {
        commands.push({label:"Ramp to Level", display:"Ramp to Level PARAM:0 on the NAME over PARAM:1 milliseconds", command: "RAMP_TO_LEVEL", 
            params:[
                { name: "LEVEL", type: "RANGE", low:0, high:100, valueType:"INTEGER"},
                { name: "TIME", type: "INTEGER" }
            ]
        });
        
        commands.push({label:"Ramp to Preset", display:"Ramp to Preset Level on the NAME over PARAM:0 milliseconds", command: "RAMP_TO_PRESET", 
            params:[
                { name: "TIME", type: "INTEGER" }
            ]
        });
    }
    if(item.capabilities.has_single_led || item.capabilities.has_double_led) {
        commands.push({label:"Set Top on color", display:"Set top LED on the NAME to PARAM:0 when on", command: "SET_TOP_LED_ON", 
            params:[{ name: "COLOR", type: "HEXCOLOR"}]
        });

        commands.push({label:"Set Top off color", display:"Set top LED on the NAME to PARAM:0 when off", command: "SET_TOP_LED_OFF", 
            params:[{ name: "COLOR", type: "HEXCOLOR"}]
        });

    }
        
    if(item.capabilities.has_double_led) {

        commands.push({label:"Set All LED Colors", display:"Set the color on all LEDs on the NAME to PARAM:0", command: "SET_ALL_LED", 
            params:[{ name: "COLOR", type: "HEXCOLOR"}]
        });

        commands.push({label:"Set Bottom on color", display:"Set top LED on the NAME to PARAM:0 when on", command: "SET_BOTTOM_LED_ON", 
            params:[{ name: "COLOR", type: "HEXCOLOR"}]
        });

        commands.push({label:"Set Bottom off color", display:"Set top LED on the NAME to PARAM:0 when off", command: "SET_BOTTOM_LED_OFF", 
            params:[{ name: "COLOR", type: "HEXCOLOR"}]
        });

    }
    
    var hasButtons=item.capabilities.single_button || item.capabilities.double_button;
    if(hasButtons) {
        commands.push({label:"Press Top Button", display:"Press the top button on the NAME", command: "PUSH_TOP_BUTTON"});
        commands.push({label:"Release Top Button", display:"Release the top button on the NAME", command: "RELEASE_TOP_BUTTON"});
        commands.push({label:"Press Bottom Button", display:"Press the bottom button on the NAME", command: "PUSH_BOTTOM_BUTTON"});
        commands.push({label:"Release Bottom Button", display:"Release the bottom button on the NAME", command: "RELEASE_BOTTOM_BUTTON"});
        commands.push({label:"Press Toggle Button", display:"Press the toggle button on the NAME", command: "PUSH_TOGGLE_BUTTON"});
        commands.push({label:"Release Toggle Button", display:"Release the toggle button on the NAME", command: "RELEASE_TOGGLE_BUTTON"});
    }

    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];
    
    var item=director.ItemTableIndexedByDevice[deviceId];
    if(!item) return(Promise.resolve(conditionals));
    var capabilities=item.capabilities;

    if(capabilities.on_off) {
        conditionals.push(new ph.Conditional("Is On","If NAME is on","ON","RADIO").toJSON())
        conditionals.push(new ph.Conditional("Is Off","If NAME is off","OFF","RADIO").toJSON())
    }
    
    if(capabilities.set_level)
        conditionals.push(new ph.Conditional("Level is",
            "If NAME level is PARAM:0 PARAM:1", 
            "CurrentVol")
            .addParamRanged("LEVEL", "SETTING", 0, 100,"INTEGER").toJSON());
                
    return Promise.resolve(conditionals);
}

/*
<capabilities>
<button_events>False</button_events>
<can_buttonpress_device>False</can_buttonpress_device>
<can_detach_buttons>False</can_detach_buttons>
<can_detach_led>False</can_detach_led>
<do_push>False</do_push>
<do_release>False</do_release>
<double_button>False</double_button>
<double_tap_bottom>False</double_tap_bottom>
<double_tap_top>False</double_tap_top>
<has_press_events>False</has_press_events>
<has_release_events>False</has_release_events>
<hide_proxy_events>False</hide_proxy_events>
<hide_proxy_properties>False</hide_proxy_properties>
<on_off>True</on_off>
<ramp_level>False</ramp_level>
<set_level>True</set_level>
<single_button>True</single_button>
<triple_tap_bottom>False</triple_tap_bottom>
<triple_tap_top>False</triple_tap_top>
</capabilities>

<capabilities>
<button_events>False</button_events>
<can_buttonpress_device>False</can_buttonpress_device>
<can_detach_buttons>False</can_detach_buttons>
<can_detach_led>False</can_detach_led>
<do_push>False</do_push>
<do_release>False</do_release>
<double_button>False</double_button>
<double_tap_bottom>False</double_tap_bottom>
<double_tap_top>True</double_tap_top>
<has_press_events>True</has_press_events>
<has_release_events>True</has_release_events>
<hide_proxy_events>False</hide_proxy_events>
<hide_proxy_properties>True</hide_proxy_properties>
<on_off>True</on_off>
<ramp_level>True</ramp_level>
<set_level>True</set_level>
<single_button>True</single_button>
<triple_tap_bottom>False</triple_tap_bottom>
<triple_tap_top>False</triple_tap_top>
</capabilities>
*/

//events
exports.getEvents=function(deviceId, eventId) {
    var BASE_EVENT_NUM = 5000;
    
    var events=[];
    var item=director.ItemTableIndexedByDevice[deviceId];
    if(!item) return(Promise.resolve(events));
    var capabilities=item.capabilities;

    if(capabilities.hide_proxy_events) return(Promise.resolve(events))
    
    var button1=(capabilities.single_button || capabilities.double_button);
    var button2=capabilities.double_button;
    
    if( button1 && capabilities.has_press_events)
        events.push({kind:"RADIO", eventId:1, display:"When NAME top button is pushed", buttonAction:"pushed", buttonName:"top"}); 
    if( button1 && capabilities.has_release_events)
        events.push({kind:"RADIO", eventId:2, display:"When NAME top button is released", buttonAction:"released", buttonName:"top"}); 

    if(button2 && capabilities.has_press_events)
        events.push({kind:"RADIO", eventId:3, display:"When NAME bottom button is pushed", buttonAction:"pushed", buttonName:"bottom"}); 
    if(button2 && capabilities.has_release_events)
        events.push({kind:"RADIO", eventId:4, display:"When NAME bottom button is released", buttonAction:"released", buttonName:"bottom"}); 

        events.push({kind:"RADIO", eventId:5, display:"When NAME level changes"});

        events.push({kind:"RADIO", eventId:5001, display:"When NAME top button is single tapped", buttonAction:"single tapped", buttonName:"top"});
    if(capabilities.double_tap_top)
        events.push({kind:"RADIO", eventId:5002, display:"When NAME top button is double tapped", buttonAction:"double tapped", buttonName:"top"});
    if(capabilities.triple_tap_top)
        events.push({kind:"RADIO", eventId:5003, display:"When NAME top button is triple tapped", buttonAction:"triple tapped", buttonName:"top"}); 

    if(button2)
        events.push({kind:"RADIO", eventId:5101, display:"When NAME bottom button is single tapped", buttonAction:"single tapped", buttonName:"bottom"}); 
    if(button2 && capabilities.double_tap_top)
        events.push({kind:"RADIO", eventId:5102, display:"When NAME bottom button is double tapped", buttonAction:"double tapped", buttonName:"bottom"}); 
    if(button2 && capabilities.triple_tap_top)
        events.push({kind:"RADIO", eventId:5103, display:"When NAME bottom button is triple tapped", buttonAction:"triple tapped", buttonName:"bottom"}); 
        
/*        events.push({kind:"RADIO", eventId:6, display:"When NAME online"}); 
        events.push({kind:"RADIO", eventId:7, display:"When NAME preset level changes"}); 
        events.push({kind:"RADIO", eventId:8, display:"When NAME click ramp rate up"}); 
        events.push({kind:"RADIO", eventId:9, display:"When NAME click ramp rate down"}); 
*/        
    
/*    var item=director.ItemTableIndexedByDevice[deviceId];
    if(deviceId && item.capabilities.has_leds) {
        getItemState(deviceId); //convert item.state to json

        var bis=item.state.BUTTON_LIST_INFO.BUTTON_INFO;
        for(var i in bis) {
            var bi=bis[i];
            for(var j in Gen2EventsEnum) {
                var evt=Gen2EventsEnum[j];
                var eventNum = BASE_EVENT_NUM + 1 + Number(j) + (Number(i) * 5); // 5 events for buttons
                events.push({name:"When NAME " + bi.NAME + " " + evt, kind:"RADIO", eventId: eventNum});
            }    
        }
        
    }
*/
    
    if(typeof(eventId)!="undefined") {
        events=sift({"eventId":eventId},events);
    }
    
    return Promise.resolve(events);
}
