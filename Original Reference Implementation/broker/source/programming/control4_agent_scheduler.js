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

    return Promise.resolve(commands); 
}

//conditionals
exports.getConditionals=function() {
    var conditionals=[];
/*{"evtName":"OnCodeItemAdded","idcodeitem":1,"iddevice":10,"idevent":1,"idparent":0,"idbefore":0,"type":2,"iddevcmdcond":100100,
"displayname":"If time = 10:23 AM","commandconditional":{"deviceconditional":{"owneridtype":"","owneriditem":-1,"name":"IF_TIME","params":{"param":
[{"name":"CONDITIONAL_XML","value":{"type":"XML","static":{"time":{"comparator":"EQ","comp_time":623}}}}]}}}}*/
//sweet baby jesus

    var comparison=[
        {display:"=",value:"EQ"},
        {display:"!=",value:"NE"},
        {display:">",value:"GT"},
        {display:">=",value:"GE"},
        {display:"<",value:"LT"},
        {display:"<=",value:"LE"}
    ]

    //Time
    conditionals.push(new ph.Conditional("Time Is",
        "If time PARAM:0 PARAM:1", 
        "IF_TIME:COMPARE")
        .addParam("COMPARISON", "LIST","STRING", comparison)
        .addParam("TIME", "TIMEOFDAY").toJSON());

    conditionals.push(new ph.Conditional("Time Between",
        "If time between PARAM:0 and PARAM:1", 
        "IF_TIME:BETWEEN")
        .addParam("OFFSET_FROM", "TIMEOFDAY")
        .addParam("OFFSET_TO", "TIMEOFDAY").toJSON());

    var sunRiseValues=[
        {display:"Before Sunrise",value:"Before:1"},
        {display:"After Sunrise",value:"After:1"},
        {display:"After Sunset",value:"After:2"},
        {display:"Before Sunset",value:"Before:2"}                
    ]
    conditionals.push(new ph.Conditional("Time near Sunrise/Sunset",
        "If time within PARAM:0 minutes of PARAM:1", 
        "IF_TIME:SUNRISE")
        .addParamRanged("OFFSET_MINUTES", 0,60, "INTEGER")
        .addParam("OFFSET_TO","LIST","STRING",sunRiseValues)
        .toJSON());
    
    conditionals.push(new ph.Conditional("Is Daytime","If time is day time","IF_TIME:DAY","RADIO").toJSON());
    conditionals.push(new ph.Conditional("Is Nighttime","If time is night time","IF_TIME:NIGHT","RADIO").toJSON());
    
    //Days
    //<c4soap name="AddCodeItem" session="0" operation="RWX" category="composer" async="False"><param name="iddevice" type="number">8</param><param name="idevent" type="number">1</param><param name="idparentcodeitem" type="number">0</param><param name="idbeforecodeitem" type="number">0</param><param name="type" type="number">2</param><param name="idcmdconddevice" type="number">100100</param><param name="displayname" type="string">If day of the week is &lt;= Monday, Tuesday or Friday</param><param name="cmdcond" type="string"><deviceconditional owneridtype="" owneriditem="-1"><name>IF_TODAY</name><params><param><name>CONDITIONAL_XML</name><value type="XML">\x0a<static><day><comparator>LE</comparator><day_current><day_name>Day</day_name><day_names><day_curday>2</day_curday><day_curday>3</day_curday><day_curday>6</day_curday></day_names></day_current></day></static></value>\x0a</param>\x0a</params></deviceconditional></param></c4soap>
    var days=[
            {display:"Sunday",value:1},
            {display:"Monday",value:2},
            {display:"Tuesday",value:3},
            {display:"Wednesday",value:4},
            {display:"Thursday",value:5},
            {display:"Friday",value:6},
            {display:"Saturday",value:7}
    ]
    
    conditionals.push(new ph.Conditional("Day of Week Is",
        "If day of the week PARAM:0 PARAM:1", 
        "IF_TODAY:COMPARE_DAY_OF_WEEK")
        .addParam("COMPARISON", "LIST","STRING", comparison)
        .addParam("DAY", "MULTISELECTLIST","INTEGER", days).toJSON());
    
    var daysOfMonth=[];
    for(var i=1;i<=31;i++) {
        daysOfMonth.push({"display":i,"id":i});
    }

    conditionals.push(new ph.Conditional("Day of Month Is",
        "If day of the month is PARAM:0 PARAM:1", 
        "IF_TODAY:MONTH")
        .addParam("COMPARISON", "LIST","STRING", comparison)
        .addParam("DAY", "MULTISELECTLIST","STRING", daysOfMonth).toJSON());

    conditionals.push(new ph.Conditional("Day of Week Between",
        "If day of the week is between PARAM:0 and PARAM:1", 
        "IF_TODAY:DAY_BETWEEN_DAY_Name")
        .addParam("DAY_FROM", "LIST","STRING", days)
        .addParam("DAY_TO", "LIST","STRING", days).toJSON());
        
    conditionals.push(new ph.Conditional("Day of Month Between",
        "If day of the month is between PARAM:0 and PARAM:1", 
        "IF_TODAY:DAY_BETWEEN_DAY_NUM")
        .addParam("DAY_FROM", "LIST","STRING", daysOfMonth)
        .addParam("DAY_TO", "LIST","STRING", daysOfMonth).toJSON());
    

    //date conditionals
    conditionals.push(new ph.Conditional("Date Is",
        "If time PARAM:0 PARAM:1", 
        "IF_DATE:COMPARE")
        .addParam("COMPARISON", "LIST","STRING", comparison)
        .addParam("DATE", "DATE").toJSON()); //Date is expected to return json object: {Day:int,Month:int,Year:int}

    conditionals.push(new ph.Conditional("Date Between",
        "If time PARAM:0 PARAM:1", 
        "IF_DATE:BETWEEN")
        .addParam("COMPARISON", "LIST","STRING", comparison)
        .addParam("DATE_FROM", "DATE")
        .addParam("DATE_TO", "DATE").toJSON());
    
    //month conditionals
    var months=[
        {display:"January",value:1},
        {display:"Februrary",value:2},
        {display:"March",value:3},
        {display:"April",value:4},
        {display:"May",value:5},
        {display:"June",value:6},
        {display:"July",value:7},
        {display:"August",value:8},
        {display:"September",value:9},
        {display:"October",value:10},
        {display:"November",value:11},
        {display:"December",value:12}
    ];

    conditionals.push(new ph.Conditional("Month Is",
        "If month PARAM:0 PARAM:1", 
        "IF_MONTH:COMPARE_MONTH")
        .addParam("COMPARISON", "LIST","STRING", comparison)
        .addParam("MONTH", "MULTISELECTLIST","STRING", months).toJSON());

    conditionals.push(new ph.Conditional("Month Between",
        "If month is between PARAM:0 and PARAM:1", 
        "IF_MONTH:MONTH_BETWEEN_MONTH_NAME")
        .addParam("MONTH_FROM", "MULTISELECTLIST","STRING", months)
        .addParam("MONTH_TO", "MULTISELECTLIST","STRING", months).toJSON());

    //year conditionals
    conditionals.push(new ph.Conditional("Year Is",
        "If year is PARAM:0", 
        "IF_YEAR:COMPARE")
        .addParamRanged("YEAR", "SETTING", 2016, 2100,"INTEGER").toJSON());
        
    conditionals.push(new ph.Conditional("Year Between",
        "If year is between PARAM:0 and PARAM:1", 
        "IF_YEAR:BETWEEN")
        .addParamRanged("YEAR_FROM", "SETTING", 2016, 2100,"INTEGER")
        .addParamRanged("YEAR_TO", "SETTING", 2016, 2100,"INTEGER").toJSON());
    
    conditionals.push(new ph.Conditional("Is Leap Year","If year is leap year","IF_LEAP","RADIO").toJSON())
    
    return Promise.resolve(conditionals);
}

function getScheduledEvents(deviceId) {
//    var item=getItem();
    if(director.directorVersion[0]=="2")
    {
        return director.sendDeviceCommandPromise(deviceId,"GET_ALL_EVENTS", {})
        .then(function(result) {
            var sevents=rh.trimResponseXMLArray(result,"events","event");
            return Promise.resolve(sevents);
        })
    }
    else {
        return director.sendDeviceCommandPromise(deviceId,"GET_ALL_ENTRIES", {})
        .then(function(result) {
            var sevents=rh.trimResponseXMLArray(result,"entries","entry");
            return Promise.resolve(sevents);
        })
    
    }
}

//events
exports.getEvents=function(deviceId, eventId) {
    
    var events=[];

    return getScheduledEvents(deviceId)
    .each(function(sevt) {
        //might need to modify this to get the timezone right.
        if(sevt.next_occurence) {
            events.push({display:"When scheduled event '"+sevt.description+"' executes", tooltip: {label:"Next occurrence:",data:new Date(sevt.next_occurence.year,sevt.next_occurence.month,sevt.next_occurence.day,sevt.next_occurence.hour, sevt.next_occurence.min)}, kind:"RADIO", 
                eventId:sevt.eventid});
        } else {
            events.push({display:"When scheduled event '"+sevt.description+"' executes", tooltip: {label:"Next occurrence:",data: "Expired"}, kind:"RADIO", 
            eventId:sevt.eventid});
        }
    })
    .then(function(){
        return events;        
    });

}

//called by programminghelper to format stored codeitems on the fly - maybe this is phase 2.  For now, just show the stored display on the client.
exports.filterCodeItem=function(codeitem) {
    //get the button names for this device.
    if(codeitem["conditional"] && codeitem["conditional"].params && Array.isArray(codeitem["conditional"].params)) {
        var params=codeitem["conditional"].params;
        if(params[0] && typeof(params[0].name)=="string") {
            var paramMatches = params[0].name.match(/CONDITIONAL_XML/);
            if(paramMatches){
                codeitem.dont_try_to_edit=true;
                //this injects dont_try_to_edit into codeitems for this type of device with CONDITIONAL_XML
                return Promise.resolve(codeitem);
            }
        }
    }
    return Promise.resolve(codeitem);
}

//take a scheduler time in "minutes since midnight aka msm" and format it in AM/PM time format
function formatTime(msm) {
    var hours=Math.floor(msm/60);
    var minutes=msm-(hours*60);
    var suffix="AM"
    if(hours>=12) suffix="PM";
    if(hours>=13)  hours-=12;
    if(hours<10) hours = "0" + hours.toString();
    if(minutes<10) minutes="0" + minutes.toString();
    return hours + ":" + minutes + " " + suffix;
}

exports.buildCommandConditional=function(cond) {
    //given the json params back from the UI, convert to something the CONDITIONAL_XML syntax can deal with.
    var name;
    if(cond.conditional) name = cond.conditional;
    else name=cond.command;
    
    var xml="";
        
    if(name=="IF_TIME:COMPARE") {
        /*
            conditionals.push(new ph.Conditional("",
        "If time PARAM:0 PARAM:1", 
        "IF_TIME:COMPARE")
        .addParam("COMPARISON", "LIST","STRING", comparison)
        .addParam("TIME", "TIMEOFDAY").toJSON());
        
        int time = m_compareTimePicker.Value.Hour * 60 + m_compareTimePicker.Value.Minute;
        xml = string.Format("<time><comparator>{0}</comparator><comp_time>{1}</comp_time></time>", GetOperator(m_compareTimeCombo.Text), time);
        */
        var cp=ph.getParam(cond.params,"COMPARISON");
        var time=ph.getParam(cond.params,"TIME");
        time.display=formatTime(time.value); //gets passed back out
        
        xml = "<time><comparator>{0}</comparator><comp_time>{1}</comp_time></time>".format(cp.value,time.value);
    }
    
    if(name=="IF_TIME:BETWEEN") {
        /*
         conditionals.push(new ph.Conditional("",
        "If time between PARAM:0 and PARAM:1", 
        "IF_TIME:BETWEEN")
        .addParam("OFFSET_FROM", "TIMEOFDAY")
        .addParam("OFFSET_TO", "TIMEOFDAY").toJSON());

        int offsetFrom = m_timeFromPicker.Value.Hour * 60 + m_timeFromPicker.Value.Minute;
        int offsetTo = m_timeToPicker.Value.Hour * 60 + m_timeToPicker.Value.Minute;
        if(offsetTo <= offsetFrom)
            offsetTo += (24 * 60);  // add one day of minutes to get next day

        xml = string.Format("<time><comparator>BT</comparator><offset_from>{0}</offset_from><offset_to>{1}</offset_to></time>", offsetFrom, offsetTo);
        */
        var of=ph.getParam(cond.params,"OFFSET_FROM");
        var ot=ph.getParam(cond.params,"OFFSET_TO");
        of.display=formatTime(of.value);
        ot.display=formatTime(ot.value);
        
        xml = "<time><comparator>BT</comparator><offset_from>{0}</offset_from><offset_to>{1}</offset_to></time>".format(of.value,ot.value);
    }
  
    if(name=="IF_TIME:SUNRISE"){  
        /*
        var sunRiseValues=[
            {display:"Before Sunrise",value:"Before:1"},
            {display:"After Sunrise",value:"After:1"},
            {display:"After Sunset",value:"After:2"},
            {display:"Before Sunset",value:"Before:2"}                
        ]
        conditionals.push(new ph.Conditional("",
            "If time within PARAM:0 minutes of PARAM:1", 
            "IF_TIME:SUNRISE")
            .addParamRanged("OFFSET_MINUTES", 0,60, "INTEGER")
            .addParam("OFFSET_TO","LIST","STRING",sunRiseValues)
            .toJSON());
        */
        var om=ph.getParam(cond.params,"OFFSET_MINUTES");
        var ot=ph.getParam(cond.params,"OFFSET_TO").value.split(":"); // Before:1 Before:2, After:1, After:2
        
        xml="<time><type>Within</type><offset_minutes>{0}</offset_minutes><offset>{1}</offset><offset_type>{2}</offset_type></time>".format(om.value,ot[0],ot[1]);
    }
    
     if(name=="IF_TIME:DAY"){
        /*
            conditionals.push(new ph.Conditional("","If time is day time","IF_TIME:DAY","RADIO").toJSON());
            xml += "<time><type>Day</type></time>";
        */
        xml = "<time><type>Day</type></time>";
    }
    if(name=="IF_TIME:NIGHT"){        
        /*
        conditionals.push(new ph.Conditional("","If time is night time","IF_TIME:NIGHT","RADIO").toJSON());    
        xml += "<time><type>Night</type></time>";
        */
        xml = "<time><type>Night</type></time>";
    }
    
    if(name=="IF_TODAY:COMPARE_DAY_OF_WEEK"){
        /*
        conditionals.push(new ph.Conditional("",
            "If day of the week PARAM:0 PARAM:1", 
            "IF_TODAY:COMPARE_DAY_OF_WEEK")
            .addParam("COMPARISON", "LIST","STRING", comparison)
            .addParam("DAY", "MULTISELECTLIST","INTEGER", days).toJSON());
        
            xml = string.Format("<day><comparator>{0}</comparator><day_current><day_name>Day</day_name><day_names>", GetOperator(m_compareDayWeekCombo.Text));
            foreach(int index in m_dayWeekList.CheckedIndices)
            {
                xml += "<day_curday>" + ((int)(index + 1)).ToString() + "</day_curday>";
            }
            xml += "</day_names></day_current></day>";
        */
        var co=ph.getParam(cond.params,"COMPARISON");
        var day=ph.getParam(cond.params,"DAY").value; //multiselect so array
        
        xml = "<day><comparator>{0}</comparator><day_current><day_name>Day</day_name><day_names>".format(co.value);
        _.each(day,function(dayval) {
            xml += "<day_curday>" + dayval + "</day_curday>";
        })
        xml += "</day_names></day_current></day>";
        
    }    
    
    if(name=="IF_TODAY:MONTH") {
        /*
        conditionals.push(new ph.Conditional("",
            "If day of the month is PARAM:0 PARAM:1", 
            "IF_TODAY:MONTH")
            .addParam("COMPARISON", "LIST","STRING", comparison)
            .addParam("DAY", "MULTISELECTLIST","STRING", daysOfMonth).toJSON());

            xml = string.Format("<day><comparator>{0}</comparator><day_current><day_name>DayNum</day_name><cur_days>", GetOperator(m_compareDayMonthCombo.Text));
            foreach(Object item in m_dayMonthList.CheckedItems)
            {
                xml += "<day_cur>" + item.ToString() + "</day_cur>";
            }
            xml += "</cur_days></day_current></day>";
        */
        var co=ph.getParam(cond.params,"COMPARISON");
        var day=ph.getParam(cond.params,"DAY").value; //multiselect so array
        
        xml = "<day><comparator>{0}</comparator><day_current><day_name>DayNum</day_name><cur_days>".format(co.value);
        _.each(day,function(dayval) {
            xml += "<day_curday>" + dayval + "</day_curday>";
        })
        xml += "</cur_days></day_current></day>";
        
    }

    if(name=="IF_TODAY:DAY_BETWEEN_DAY_Name") {   
        /*    
        conditionals.push(new ph.Conditional("",
            "If day of the week is between PARAM:0 and PARAM:1", 
            "IF_TODAY:DAY_BETWEEN_DAY_Name")
            .addParam("DAY_FROM", "LIST","STRING", days)
            .addParam("DAY_TO", "LIST","STRING", days).toJSON());
            
            xml = string.Format("<day><comparator>BT</comparator><day_between><day_name>Day</day_name><dayname_from>{0}</dayname_from><dayname_to>{1}</dayname_to></day_between></day>",
            m_dayWeekFromCombo.SelectedIndex + 1, m_dayWeekToCombo.SelectedIndex + 1);

        */
        var df=ph.getParam(cond.params,"DAY_FROM");
        var dt=ph.getParam(cond.params,"DAY_TO");
        xml = "<day><comparator>BT</comparator><day_between><day_name>Day</day_name><dayname_from>{0}</dayname_from><dayname_to>{1}</dayname_to></day_between></day>"
            .format(df.value,dt.value); //day names from above days array numbered from 1            
    }      
    
    if(name=="IF_TODAY:DAY_BETWEEN_DAY_NUM") {
        /*
        conditionals.push(new ph.Conditional("",
            "If day of the month is between PARAM:0 and PARAM:1", 
            "IF_TODAY:DAY_BETWEEN_DAY_NUM")
            .addParam("DAY_FROM", "LIST","STRING", daysOfMonth)
            .addParam("DAY_TO", "LIST","STRING", daysOfMonth).toJSON());

            xml = string.Format("<day><comparator>BT</comparator><day_between><day_name>DayNum</day_name><day_from>{0}</day_from><day_to>{1}</day_to></day_between></day>",
                m_dayMonthFromCombo.Text, m_dayMonthToCombo.Text);
        */
        var df=ph.getParam(cond.params,"DAY_FROM");
        var dt=ph.getParam(cond.params,"DAY_TO");
        
        xml="<day><comparator>BT</comparator><day_between><day_name>DayNum</day_name><day_from>{0}</day_from><day_to>{1}</day_to></day_between></day>"
            .format(df.value,dt.value);            
        
    }
    
    if(name=="IF_DATE:COMPARE"){
    /*
        conditionals.push(new ph.Conditional("",
        "If time PARAM:0 PARAM:1", 
        "IF_DATE:COMPARE")
        .addParam("COMPARISON", "LIST","STRING", comparison)
        .addParam("DATE", "DATE").toJSON());
        
        xml = string.Format("<date><comparator>{0}</comparator><date_current><date_curr_dd>{1}</date_curr_dd><date_curr_mm>{2}</date_curr_mm><date_curr_yy>{3}</date_curr_yy></date_current></date>", 
            GetOperator(m_compareDateCombo.Text), m_datePicker.Value.Day, m_datePicker.Value.Month, m_datePicker.Value.Year);
    */
        var co=ph.getParam(cond.params,"COMPARISON");
        var dt=ph.getParam(cond.params,"DATE").value; //object {Day: int, Month: int, Year: int}
        xml="<date><comparator>{0}</comparator><date_current><date_curr_dd>{1}</date_curr_dd><date_curr_mm>{2}</date_curr_mm><date_curr_yy>{3}</date_curr_yy></date_current></date>"
            .format(co.value,dt.Day,dt.Month,dt.Year);
    }    

    if(name=="IF_DATE:BETWEEN"){
    /*
        conditionals.push(new ph.Conditional("",
        "If time PARAM:0 PARAM:1", 
        "IF_DATE:BETWEEN")
        .addParam("COMPARISON", "LIST","STRING", comparison)
        .addParam("DATE_FROM", "DATE")
        .addParam("DATE_TO", "DATE").toJSON());

        xml = string.Format("<date><comparator>BT</comparator><date_between>" +
        "<date_from_dd>{0}</date_from_dd><date_from_mm>{1}</date_from_mm><date_from_yy>{2}</date_from_yy>" +
        "<date_to_dd>{3}</date_to_dd><date_to_mm>{4}</date_to_mm><date_to_yy>{5}</date_to_yy>" +
        "</date_between></date>", 
        m_dateFromPicker.Value.Day, m_dateFromPicker.Value.Month, m_dateFromPicker.Value.Year,
        m_dateToPicker.Value.Day, m_dateToPicker.Value.Month, m_dateToPicker.Value.Year);

    */
        var df=ph.getParam(cond.params,"DATE_FROM");
        var dt=ph.getParam(cond.params,"DATE_TO").value; //object {Day: int, Month: int, Year: int}
        xml="<date><comparator>BT</comparator><date_between>" +
        "<date_from_dd>{0}</date_from_dd><date_from_mm>{1}</date_from_mm><date_from_yy>{2}</date_from_yy>" +
        "<date_to_dd>{3}</date_to_dd><date_to_mm>{4}</date_to_mm><date_to_yy>{5}</date_to_yy>" +
        "</date_between></date>"
            .format(df.Day,df.Month,df.Year, dt.Day,dt.Month,dt.Year);
    }
    
    if(name=="IF_MONTH:COMPARE_MONTH") {
    /*
        conditionals.push(new ph.Conditional("",
        "If month PARAM:0 PARAM:1", 
        "IF_MONTH:COMPARE_MONTH")
        .addParam("COMPARISON", "LIST","STRING", comparison)
        .addParam("MONTH", "MULTISELECTLIST","STRING", months).toJSON());

        xml = string.Format("<month><comparator>{0}</comparator><month_current><month_names>", GetOperator(m_compareMonthCombo.Text));
        foreach(int index in m_monthList.CheckedIndices)
        {                       
            xml += "<month_curr>" + ((int)(index + 1)).ToString() + "</month_curr>";                        
        }
        xml += "</month_names></month_current></month>";
    */
        var co=ph.getParam(cond.params,"COMPARISON");
        var month=ph.getParam(cond.params,"MONTH").value; //multiselect so array
        
        xml="<month><comparator>{0}</comparator><month_current><month_names>".format(co.value)
        _.each(month,function(monthval) {
            xml += "<month_curr>" + monthval + "</month_curr>";
        })
        xml += "</month_names></month_current></month>";
    }
    
    if(name=="IF_MONTH:MONTH_BETWEEN_MONTH_NAME")
    {
    /*
        conditionals.push(new ph.Conditional("",
        "If month is between PARAM:0 and PARAM:1", 
        "IF_MONTH:MONTH_BETWEEN_MONTH_NAME")
        .addParam("MONTH_FROM", "MULTISELECTLIST","STRING", months)
        .addParam("MONTH_TO", "MULTISELECTLIST","STRING", months).toJSON());

        xml = string.Format("<month><comparator>BT</comparator><month_between><month_from>{0}</month_from><month_to>{1}</month_to></month_between></month>", 
            m_monthFromPicker.SelectedIndex + 1, m_monthToPicker.SelectedIndex + 1);
    */
        var mf=ph.getParam(cond.params,"MONTH_FROM").value; //multiselect so array
        var mt=ph.getParam(cond.params,"MONTH_TO").value; //multiselect so array
        xml="<month><comparator>BT</comparator><month_between><month_from>{0}</month_from><month_to>{1}</month_to></month_between></month>"
            .format(mf.value,mt.value);
    }
    
    if(name=="IF_YEAR:COMPARE") {
    /*
        conditionals.push(new ph.Conditional("",
        "If year is PARAM:0", 
        "IF_YEAR:COMPARE")
        .addParamRanged("YEAR", "SETTING", 2016, 2100,"INTEGER").toJSON());
    
        xml = string.Format("<year><comparator>{0}</comparator><year_current><year_curr>{1}</year_curr></year_current></year>", 
        GetOperator(m_compareYearCombo.Text), m_yearPicker.Value.Year);
    */
        var y=ph.getParam(cond.params,"YEAR");
        xml="<year><comparator>{0}</comparator><year_current><year_curr>{1}</year_curr></year_current></year>"
            .format(y.value);
    }    
    
    
    if(name=="IF_YEAR:BETWEEN"){
        /*        
        conditionals.push(new ph.Conditional("",
            "If year is between PARAM:0 and PARAM:1", 
            "IF_YEAR:BETWEEN")
            .addParamRanged("YEAR_FROM", "SETTING", 2016, 2100,"INTEGER")
            .addParamRanged("YEAR_TO", "SETTING", 2016, 2100,"INTEGER").toJSON());
            
            xml = string.Format("<year><comparator>BT</comparator><year_between><year_from>{0}</year_from><year_to>{1}</year_to></year_between></year>",
            m_yearFromPicker.Value.Year, m_yearToPicker.Value.Year);
        */
        var yf=ph.getParam(cond.params,"YEAR_FROM");
        var yt=ph.getParam(cond.params,"YEAR_TO");
        xml="<year><comparator>BT</comparator><year_between><year_from>{0}</year_from><year_to>{1}</year_to></year_between></year>"
            .format(yf.value,yt.value);
    }

    if(name=="IF_LEAP")  {  
        /*
            conditionals.push(new ph.Conditional("","If year is leap year","IF_LEAP","RADIO").toJSON())
            xml = "<year><leap><year_leap>LEAP_YEAR</year_leap></leap></year>";
        */
        xml = "<year><leap><year_leap>LEAP_YEAR</year_leap></leap></year>";
    }
    
    //tack on the rest of the code item...
    var outXML="";
    if(xml!="") {
        var conditionalTemplate='<deviceconditional><name>{0}</name><params><param><name>CONDITIONAL_XML</name><value type="XML"><static>';
        var conditionalname=name.split(/:/)[0]; //pull off first part of name
        outXML=conditionalTemplate.format(conditionalname);
        outXML+=xml;
        outXML+="</static></value></param></params></deviceconditional>";
    }
    cond.cmdCondBody=outXML;
//    ph.formatCmdCondDisplay(cond); //adds to cond.formattedDisplay.
}

//how the hell to parse current codeitems -- do this later.  just display for now.