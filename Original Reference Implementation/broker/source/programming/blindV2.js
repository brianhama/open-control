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
  if (m_driver.HasBlinds)
0344             {
0345                 radioOpen.Visible = true;
0346                 radioClose.Visible = true;
0347                 radioToggle.Visible = true;
0348                 radioStop.Visible = m_driver.CanBlindsStop;
0349 
0350                 if (m_driver.CanSetBlindsLevels)
0351                 {
0352                     radioLevel.Visible = true;
0353                     numericUpDownLevel.Visible = true;
0354 
0355                     numericUpDownLevel.Value = m_driver.CurrentBlindLevel;
0356                 }
0357                 else
0358                 {
0359                     radioLevel.Visible = false;
0360                     numericUpDownLevel.Visible = false;
0361                 }
0362 
0363                 if (m_driver.HasBlindsPresets)
0364                 {
0365                     radioPreset.Visible = true;
0366                     comboBoxPreset.Visible = true;
0367 
0368                     PopualateBlindsPresets();
0369                 }
0370                 else
0371                 {
0372                     radioPreset.Visible = false;
0373                     comboBoxPreset.Visible = false;
0374                 }
0375             }
0376             else
0377             {
0378                 radioOpen.Visible = false;
0379                 radioClose.Visible = false;
0380                 radioToggle.Visible = false;
0381                 radioStop.Visible = false;
0382                 radioLevel.Visible = false;
0383                 numericUpDownLevel.Visible = false;
0384                 radioPreset.Visible = false;
0385                 comboBoxPreset.Visible = false;
0386             }
0387 
0388 
0389             if (m_driver.HasLouvers)
0390             {
0391                 radioLouverOpen.Visible = true;
0392                 radioButtonLouversClose.Visible = true;
0393                 radioButtonToggleLouvers.Visible = true;
0394                 radioButtonStopLouvers.Visible = m_driver.CanLouversStop;
0395 
0396                 if (m_driver.CanSetLouversLevels)
0397                 {
0398                     radioButtonLouverLevel.Visible = true;
0399                     numericUpDownLouverLevel.Visible = true;
0400 
0401                     numericUpDownLouverLevel.Value = m_driver.CurrentLouverLevel;
0402                 }
0403                 else
0404                 {
0405                     radioButtonLouverLevel.Visible = false;
0406                     numericUpDownLouverLevel.Visible = false;
0407                 }
0408 
0409                 if (m_driver.HasLouversPresets)
0410                 {
0411                     radioButtonLouverPreset.Visible = true;
0412                     comboBoxLouverPreset.Visible = true;
0413 
0414                     PopualateLouverPresets();
0415                 }
0416                 else
0417                 {
0418                     radioButtonLouverPreset.Visible = false;
0419                     comboBoxLouverPreset.Visible = false;
0420                 }
0421 
0422             }
0423             else
0424             {
0425                 radioLouverOpen.Visible = false;
0426                 radioButtonLouversClose.Visible = false;
0427                 radioButtonToggleLouvers.Visible = false;
0428                 radioButtonStopLouvers.Visible = false;
0429                 radioButtonLouverLevel.Visible = false;
0430                 numericUpDownLouverLevel.Visible = false;
0431                 radioButtonLouverPreset.Visible = false;
0432                 comboBoxLouverPreset.Visible = false;
0433             }
0434 
0435             if (m_driver.HasBlinds)
0436             {
0437                 radioOpen.Checked = true;
0438                 CurrentCommand = Command.BLINDS_OPEN;
0439                 Send(m_driver.Commands[(int)CurrentCommand]);
0440             }
0441             else
0442             {
0443                 if (m_driver.HasLouvers)
0444                 {
0445                     radioLouverOpen.Checked = true;
0446                     CurrentCommand = Command.LOUVERS_OPEN;
0447                     Send(m_driver.Commands[(int)CurrentCommand]);
0448                 }
0449             }
0450         }
*/

//commands
exports.getCommands=function(deviceId) {
    var commands=[];
    
    var item=director.ItemTableIndexedByDevice[deviceId];
    
    if(!item) return(Promise.resolve(commands));
    
    var capabilities=item.capabilities;
    
    if(capabilities.has_louvers) {
        commands.push({label: "Open Louvers", display:"Open NAME Louvers", command: "LOUVERS_OPEN"});
        commands.push({label: "Close Louvers", display:"Close NAME Louvers", command: "LOUVERS_CLOSE"});
        commands.push({label: "Toggle Louvers", display:"Toggle NAME Louvers", command: "LOUVERS_TOGGLE"});

        if(capabilities.can_stop_louvers)
            commands.push({label: "Stop Louvers", display:"Stop NAME Louvers", command: "LOUVERS_STOP"});
        if(capabilities.can_designate_louvers_level)            
            commands.push({label: "Set Louvers To Level", display:"Set NAME Louvers Level to PARAM:0", command: "LOUVERS_GOTO_LEVEL", 
                params:[{ name: "LEVEL", type: "RANGE", low:0, high:100, valueType:"INTEGER"}],
            });
        
        if(capabilities.louvers_preset_count>0) {
            var presetsList=[];
            for(var i=1;i<=capabilities.louvers_preset_count;i++){
                presetsList.push({value:i, display:"Preset " + i})
            }
            
            commands.push({label: "Go to Louvers Preset", display:"NAME Go To Louvers Preset PARAM:0", command: "LOUVERS_GOTO_PRESET", 
                params:[
                    {name: "EmergencyType", type:"LIST", values: presetsList, valueField:"value", valueDisplay:"{display}", valueType:"STRING"},
                    {name: "UserCode", type:"HIDDEN", value:"", valueType:"STRING"},
                    {name: "InterfaceID", type:"HIDDEN", value:"DirectorProgramming", valueType:"STRING"}
                ]});            
        }
    }

    if(capabilities.has_blinds) {
        commands.push({label: "Open Blinds", display:"Open NAME Blinds", command: "BLINDS_OPEN"});
        commands.push({label: "Close Blinds", display:"Close NAME Blinds", command: "BLINDS_CLOSE"});
        commands.push({label: "Toggle Blinds", display:"Toggle NAME Blinds", command: "BLINDS_TOGGLE"});

        if(capabilities.can_stop_blinds)
            commands.push({label: "Stop Blinds", display:"Stop NAME Blinds", command: "BLINDS_STOP"});
        if(capabilities.can_designate_blinds_level)            
            commands.push({label: "Set Blinds to Level", display:"Set NAME Blinds Level to PARAM:0", command: "BLINDS_GOTO_LEVEL", 
                params:[{ name: "LEVEL", type: "RANGE", low:0, high:100, valueType:"INTEGER"}],
            });
        
        if(capabilities.blinds_preset_count>0) {
            var presetsList=[];
            for(var i=1;i<=capabilities.blinds_preset_count;i++){
                presetsList.push({value:i,display:"Preset " + i})
            }
            
            commands.push({label: "Go to Blinds Preset", display:"NAME Go To Blinds Preset PARAM:0", command: "BLINDS_GOTO_PRESET", 
                params:[
                    {name: "EmergencyType", type:"LIST", values: presetsList, valueField:"value", valueDisplay:"{display}", valueType:"STRING"},
                    {name: "UserCode", type:"HIDDEN", value:"", valueType:"STRING"},
                    {name: "InterfaceID", type:"HIDDEN", value:"DirectorProgramming", valueType:"STRING"}
                ]});            
        }
    }
    
/* 
0098             Commands.Add(new DriverCommand((int)Command.LOUVERS_OPEN, Command.LOUVERS_OPEN.ToString(),
0099                 "Open " + Defs.Format_Name + " Louvers"));
0100             Commands.Add(new DriverCommand((int)Command.LOUVERS_CLOSE, Command.LOUVERS_CLOSE.ToString(),
0101                 "Close " + Defs.Format_Name + " Louvers"));
0102             Commands.Add(new DriverCommand((int)Command.LOUVERS_STOP, Command.LOUVERS_STOP.ToString(),
0103                 "Stop " + Defs.Format_Name + " Louvers"));
0104             Commands.Add(new DriverCommand((int)Command.LOUVERS_TOGGLE, Command.LOUVERS_TOGGLE.ToString(),
0105                 "Toggle " + Defs.Format_Name + " Louvers"));
0106             Commands.Add(new DriverCommand((int)Command.LOUVERS_GOTO_PRESET, Command.LOUVERS_GOTO_PRESET.ToString(),
0107                 Defs.Format_Name + " Louvers Go To Preset " + Defs.Format_Variable));
0108             Commands.Add(new DriverCommand((int)Command.LOUVERS_GOTO_LEVEL, Command.LOUVERS_GOTO_LEVEL.ToString(),
0109                 "Set " + Defs.Format_Name + " Louver Level to " + Defs.Format_Variable));
0110 
*/    
    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function(deviceId) {
    var conditionals=[];

    var item=director.ItemTableIndexedByDevice[deviceId];
    
    if(!item) return(Promise.resolve(commands));
    
    var capabilities=item.capabilities;

//add has blinds, etc here.


    if(capabilities.has_blinds) {

        conditionals.push(new ph.Conditional("Blind Is Open","If NAME blinds are open","BLINDS_OPEN","RADIO").toJSON())
        conditionals.push(new ph.Conditional("Blind Is Closed","If NAME blinds are closed","BLINDS_CLOSED","RADIO").toJSON())
        
        if(capabilities.blinds_preset_count>0) {
            var presetsList=[];
            for(var i=1;i<=capabilities.blinds_preset_count;i++){
                presetsList.push({value:i,display:"Preset " + i})
            }

            conditionals.push(new ph.Conditional("Blind Preset Is",
                "If NAME Blinds Preset PARAM:0 PARAM:1", "BLINDS_AT_PRESET")
                .addEqualityConditional()
                .addParam("VALUE","LIST","INTEGER", presetsList).toJSON()); 
        }
        
        /*{"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":201,"idevent":1,"idparent":0,"idbefore":0,"type":2,"iddevcmdcond":201,
        "displayname":"If NAME Blinds Level <= 100","commandconditional":{"deviceconditional":{"owneridtype":"","owneriditem":-1,
        "name":"BLINDS_LEVEL","conditional":"LESS_THAN_OR_EQUAL",
        "params":{"param":[{"name":"VALUE","value":{"type":"INTEGER","static":100}}]}}}}
        */
        if(capabilities.can_designate_blinds_level) {
            conditionals.push(new ph.Conditional("Level is",
                "If NAME Blinds Level PARAM:0 PARAM:1", 
                "BLINDS_LEVEL")
                .addComparisonConditional()
                .addParamRanged("VALUE", 0, 100,"INTEGER").toJSON());
        }
    }
    if(capabilities.has_louvers) {

        conditionals.push(new ph.Conditional("Louvers Are Open","If NAME louvers are open","LOUVERS_OPEN","RADIO").toJSON())
        conditionals.push(new ph.Conditional("Louvers Are Closed","If NAME louvers are closed","LOUVERS_CLOSED","RADIO").toJSON())

        if(capabilities.louvers_preset_count>0) {
            var presetsList=[];
            for(var i=1;i<=capabilities.louvers_preset_count;i++){
                presetsList.push({value:i,display:"Preset " + i})
            }

            conditionals.push(new ph.Conditional("Louvers Preset Is",
                "If NAME Louvers Preset PARAM:0 PARAM:1", "LOUVERS_AT_PRESET")
                .addEqualityConditional()
                .addParam("VALUE","LIST","INTEGER",presetsList).toJSON());
        }
        
        if(capabilities.can_designate_blinds_level)
            conditionals.push(new ph.Conditional("Level is",
                "If NAME Louvers Level PARAM:0 PARAM:1", 
                "LOUVERS_LEVEL")
                .addComparisonConditional()
                .addParamRanged("VALUE", 0, 100,"INTEGER").toJSON());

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
//BLINDS_OPEN = 1, BLINDS_CLOSE, BLINDS_STOP, BLINDS_LEVEL_CHANGED, BLINDS_PRESET_CHANGED,
//LOUVERS_OPEN, LOUVERS_CLOSE, LOUVERS_STOP, LOUVERS_LEVEL_CHANGED, LOUVERS_PRESET_CHANGED

    var item=director.ItemTableIndexedByDevice[deviceId];
    
    if(!item) return(Promise.resolve(commands));

    var capabilities=item.capabilities;
    
    if(capabilities.has_blinds) {
        events.push({name:"Blinds Open", kind:"RADIO", eventId:1, display:"When NAME blinds open"});
        events.push({name:"Blinds Close", kind:"RADIO", eventId:2, display:"When NAME blinds close"});
        if(capabilities.can_stop_blinds)
            events.push({name:"Blinds Stop", kind:"RADIO", eventId:3, display:"When NAME blinds stop"});
        if(capabilities.can_designate_blinds_level)            
            events.push({name:"Blinds Level Changes", kind:"RADIO", eventId:4, display:"When NAME blinds level changes"});
        if(capabilities.blinds_preset_count>0)  
            events.push({name:"Blinds Preset Changes", kind:"RADIO", eventId:5, display:"When NAME blinds preset changes"});
        
    }

    if(capabilities.has_louvers) { 
        events.push({name:"Louvers Open", kind:"RADIO", eventId:6, display:"When NAME louvers open"});
        events.push({name:"Louvers Close", kind:"RADIO", eventId:7, display:"When NAME louvers close"});
        if(capabilities.can_stop_louvers)
            events.push({name:"Louvers Stop Moving", kind:"RADIO", eventId:8, display:"When NAME louvers stop moving"});
        if(capabilities.can_designate_louvers_level)
            events.push({name:"Louvers Level Changes", kind:"RADIO", eventId:9, display:"When NAME louvers level changes"});
        if(capabilities.louvers_preset_count>0)
            events.push({name:"Louvers Preset Changes", kind:"RADIO", eventId:10, display:"When NAME louvers preset changes"});        
    }
   
    return Promise.resolve(events);

}
