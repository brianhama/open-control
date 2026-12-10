use c4_drivers::{DriverPackage, DriverRuntime, HostEffect, PackageLimits, RuntimeConfig};

fn runtime(source: &str) -> DriverRuntime {
    let source = source.replace("]]>", "]]]]><![CDATA[>");
    let package = DriverPackage::from_xml(
        &format!("<devicedata><config><script><![CDATA[{source}]]></script></config></devicedata>"),
        PackageLimits::default(),
    )
    .unwrap();
    DriverRuntime::new(&package, RuntimeConfig::default()).unwrap()
}

#[test]
fn binary_encodings_and_xml_follow_documented_shapes() {
    let runtime = runtime(
        r#"
        function OnDriverLateInit()
            local binary=string.char(0,1,127,128,255)
            assert(C4:Base64Encode('hello')=='aGVsbG8=')
            assert(C4:Base64Decode(C4:Base64Encode(binary))==binary)
            assert(C4:Base64Decode('%%%')=='')
            assert(C4:Base64Decode('YQ')=='')
            assert(C4:Base64Decode('Y Q==\n')=='a')
            assert(C4:Base64Decode('YR==')=='a')
            assert(C4:Base64Decode('YQ=='..string.char(0)..'invalid')=='a')
            assert(C4:XmlEscapeString('a'..string.char(0)..'<b')=='a')
            assert(C4:Decode(C4:Encode(binary,'HEX'),'HEX')==binary)
            assert(C4:Encode(binary,'HEX')=='00017f80ff')
            assert(C4:Encode(binary,'NONE')==binary)
            local result,err=C4:Encode('x','unknown'); assert(result=='78' and err==nil)
            assert(select('#',C4:Encode('hello','BASE64'))==2)
            assert(select('#',C4:Decode('0080ff','HEX'))==2)
            result,err=C4:Decode('0xz','HEX'); assert(result==nil and err=='Failed to decode the data: "Failed to decode"')
            assert(C4:XmlEscapeString([[<&>"']])==[[&lt;&amp;&gt;&quot;&apos;]])
            local root=C4:ParseXml([[<args a="x&amp;y"><arg name="thing">hello &lt; world</arg><empty/></args>]])
            assert(root.Name=='args' and root.Value=='' and root.Attributes.a=='x&y')
            assert(root.ChildNodes[1].Name=='arg' and root.ChildNodes[1].Attributes.name=='thing')
            assert(root.ChildNodes[1].Value=='hello < world')
            assert(type(root.ChildNodes[2].ChildNodes)=='table' and #root.ChildNodes[2].ChildNodes==0)
            assert(type(root.ChildNodes[2].Attributes)=='table')
            assert(C4:ParseXml('<broken>')==nil)
            assert(C4:ParseXml([[<!DOCTYPE x [<!ENTITY a SYSTEM 'file:///etc/passwd'>]><x>&a;</x>]]).Value=='&a;')
            -- These cases are regression fixtures from the original native
            -- pugixml + Lua table-converter oracle, not XML-spec assumptions.
            local ns=C4:ParseXml([[<p:root xmlns:p='urn:x' p:a='value'><p:child/></p:root>]])
            assert(ns.Name=='p:root' and ns.Attributes['xmlns:p']=='urn:x' and ns.Attributes['p:a']=='value')
            assert(ns.ChildNodes[1].Name=='p:child')
            assert(C4:ParseXml('<a/><b/>').Name=='a')
            assert(C4:ParseXml('<a>&unknown;</a>').Value=='&unknown;')
            assert(C4:ParseXml('<root> left <b/> right </root>').Value==' left ')
            assert(C4:ParseXml('<a>   <![CDATA[  ]]><b/></a>').Value=='  ')
        end
    "#,
    );
    assert!(runtime.lifecycle("OnDriverLateInit").unwrap());
}

#[test]
fn json_preserves_control4_markers_arrays_nulls_and_failures() {
    let runtime = runtime(
        r#"
        function OnDriverLateInit()
            assert(C4:JsonEncode('Bar')=='{":string:":"Bar"}')
            assert(C4:JsonDecode('{":number:":42}')==42)
            assert(C4:JsonDecode(C4:JsonEncode(false))==false)
            local object=C4:JsonDecode(C4:JsonEncode({'one','two'}))
            assert(object['1']=='one' and object[1]==nil)
            local array=C4:JsonDecode(C4:JsonEncode({'one','two'},false,true))
            assert(array[1]=='one' and array[2]=='two')
            local symmetric=C4:JsonDecode(C4:JsonEncode({[2]='two'},false,false,true))
            assert(symmetric[2]=='two' and symmetric['2']==nil)
            assert(C4:JsonEncode({x='y'},true):find('\n'))
            assert(type(C4:JsonDecode('{"x":null}').x)=='table')
            local null=C4:JsonDecode('{"x":null}',true).x
            assert(type(null)=='userdata' and null==c4json.null)
            assert(C4:JsonEncode({x=null})=='{"x":null}')
            local value,err=C4:JsonDecode('{broken'); assert(value==nil and type(err)=='string')
            value,err=C4:JsonEncode({x=function() end}); assert(value==nil and type(err)=='string')
            local t={};t.self=t;value,err=C4:JsonEncode(t);assert(value==nil and err:find('recursive'))
        end
    "#,
    );
    assert!(runtime.lifecycle("OnDriverLateInit").unwrap());
}

#[test]
fn variables_allocate_ids_and_self_writes_do_not_notify_the_driver() {
    let runtime = runtime(
        r#"
        function OnVariableChanged(name) error('self write must not notify') end
        function OnDriverInit()
            local ok,id=C4:AddVariable(1002,'Foo','STRING'); assert(ok and id==1002)
            ok,id=C4:AddVariable('Biz','Baz','STRING'); assert(ok and id==1001)
            ok,id=C4:AddVariable('Yaz','Yap','STRING'); assert(ok and id==1003)
            assert(C4:AddVariable(1002,'duplicate','STRING')==false)
            assert(C4:AddVariable('Biz','duplicate','STRING')==false)
            assert(C4:AddVariable('Bool','true','BOOL')==false)
            assert(Variables.Biz=='Baz')
        end
        function OnDriverLateInit()
            C4:SetVariable('Biz','changed'); assert(Variables.Biz=='changed')
            assert(C4:GetVariable(1,1001)=='changed' and C4:GetDeviceVariable(1,1002)=='Foo')
            assert(C4:GetVariable(999,1001)==nil)
            C4:DeleteVariable('Biz'); assert(Variables.Biz==nil and C4:GetVariable(1,1001)==nil)
        end
    "#,
    );
    runtime.lifecycle("OnDriverInit").unwrap();
    runtime.lifecycle("OnDriverLateInit").unwrap();
    assert_eq!(runtime.variables().len(), 2);
    let effects = runtime.drain_effects();
    assert_eq!(
        effects
            .iter()
            .filter(|e| matches!(e, HostEffect::VariableAdded { .. }))
            .count(),
        3
    );
    assert!(effects.iter().any(|e| matches!(e, HostEffect::VariableChanged { variable_id: 1001, value, .. } if value=="changed")));
}

#[test]
fn legacy_timers_expire_cancel_and_repeat_with_real_callback_state() {
    let runtime = runtime(
        r#"
        count=0
        function OnDriverLateInit()
            once=C4:AddTimer(10,'SECONDS')
            repeat_timer=C4:AddTimer(1,'SECONDS',true)
            local canceled=C4:AddTimer(1,'MILLISECONDS'); assert(C4:KillTimer(canceled)==0)
        end
        function OnTimerExpired(id)
            if id==repeat_timer then count=count+1; C4:DebugLog('repeat '..count); if count==3 then repeat_timer=C4:KillTimer(repeat_timer) end
            elseif id==once then C4:DebugLog('once') else error('canceled timer fired') end
        end
    "#,
    );
    runtime.lifecycle("OnDriverLateInit").unwrap();
    runtime.drain_effects();
    assert_eq!(runtime.poll_timers_at(20_000).unwrap(), 4);
    let effects = runtime.drain_effects();
    assert_eq!(
        effects
            .iter()
            .filter(|effect| matches!(effect, HostEffect::DebugLog { .. }))
            .count(),
        4
    );
    assert_eq!(runtime.poll_timers_at(40_000).unwrap(), 0);
}

#[test]
fn matches_seven_tables_observed_from_original_native_converter() {
    let fixtures: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/parse_xml_original.json")).unwrap();
    for case in fixtures["cases"].as_array().unwrap() {
        let xml = case["input"].as_str().unwrap();
        let source = format!(
            r#"
            local function emit(v,p)
                p=p or ''
                if type(v)=='table' then
                    local keys={{}}; for k in pairs(v)do keys[#keys+1]=k end
                    table.sort(keys,function(a,b)return tostring(a)<tostring(b)end)
                    for _,k in ipairs(keys)do emit(v[k],p..'/'..tostring(k))end
                    if #keys==0 then print(p..'=TABLE')end
                else print(p..'='..string.format('%q',tostring(v)))end
            end
            function OnDriverLateInit() emit(C4:ParseXml([====[{xml}]====])) end
        "#
        );
        let vm = runtime(&source);
        vm.lifecycle("OnDriverLateInit").unwrap();
        let lines: Vec<String> = vm
            .drain_effects()
            .into_iter()
            .map(|effect| match effect {
                HostEffect::DebugLog { message } => message,
                _ => panic!("unexpected effect"),
            })
            .collect();
        let expected: Vec<String> = case["expected_flattened_lua_table"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(lines, expected, "XML fixture: {xml}");
    }
}

#[test]
fn driver_metadata_helpers_preserve_inner_xml_and_capture_error_level() {
    let xml = r#"<devicedata><version>27</version><custom attr="a&gt;b"><inside k="x"/>tail</custom><capabilities><has_pan>False</has_pan></capabilities><config><script><![CDATA[
        function OnDriverLateInit()
            assert(C4:GetDriverConfigInfo('version')=='27')
            assert(C4:GetDriverConfigInfo('custom')=='<inside k="x"/>tail')
            assert(C4:GetCapability('has_pan')=='False')
            assert(C4:GetDriverConfigInfo('missing')=='')
            assert(select('#',C4:GetCapability('missing'))==0)
            C4:ErrorLog('captured error level')
        end
    ]]></script></config></devicedata>"#;
    let package = DriverPackage::from_xml(xml, PackageLimits::default()).unwrap();
    let vm = DriverRuntime::new(&package, RuntimeConfig::default()).unwrap();
    vm.lifecycle("OnDriverLateInit").unwrap();
    assert_eq!(
        vm.drain_effects(),
        vec![HostEffect::ErrorLog {
            message: "captured error level".into()
        }]
    );
}

#[test]
fn json_encoding_matches_original_native_synthetic_cases() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/json_encode_original.json")).unwrap();
    for case in fixture["cases"].as_array().unwrap() {
        let source = format!(
            "local nullValue=c4json.null; function OnDriverLateInit() print(C4:JsonEncode({}, {}, {}, {})) end",
            case["expression"].as_str().unwrap(),
            case["formatted"],
            case["encode_arrays"],
            case["symmetric"],
        );
        let vm = runtime(&source);
        vm.lifecycle("OnDriverLateInit").unwrap();
        assert_eq!(
            vm.drain_effects(),
            vec![HostEffect::DebugLog {
                message: case["expected"].as_str().unwrap().into(),
            }],
            "native JSON case: {}",
            case["name"]
        );
    }
}

#[test]
fn undeclared_property_self_write_matches_original_no_change_behavior() {
    let package = DriverPackage::from_xml(
        r#"<devicedata><config><properties><property><name>Known</name><default>seed</default></property></properties><script><![CDATA[
            function OnPropertyChanged(name) error('self write notified callback') end
            function OnDriverInit()
                assert(select('#',C4:UpdateProperty('Known','changed'))==0)
                assert(Properties.Known=='changed')
                assert(select('#',C4:UpdateProperty('Missing','ignored'))==0)
                assert(Properties.Missing==nil)
            end
        ]]></script></config></devicedata>"#,
        PackageLimits::default(),
    ).unwrap();
    let vm = DriverRuntime::new(&package, RuntimeConfig::default()).unwrap();
    assert!(vm.lifecycle("OnDriverInit").unwrap());
    assert_eq!(
        vm.drain_effects(),
        vec![HostEffect::PropertyUpdated {
            name: "Known".into(),
            value: "changed".into(),
        }]
    );
}

#[test]
fn encoding_helpers_match_nine_original_native_byte_cases() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/encoding_original.json")).unwrap();
    let lua_bytes = |hex: &str| {
        let numbers: Vec<String> = hex
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16)
                    .unwrap()
                    .to_string()
            })
            .collect();
        format!("string.char({})", numbers.join(","))
    };
    for case in fixture["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let api = name.split('.').next().unwrap();
        let source = format!(
            "function OnDriverLateInit() assert(C4:{api}({})=={},'original {name}') end",
            lua_bytes(case["input_hex"].as_str().unwrap()),
            lua_bytes(case["expected_hex"].as_str().unwrap())
        );
        let vm = runtime(&source);
        vm.lifecycle("OnDriverLateInit").unwrap();
    }
}

#[test]
fn missing_variables_and_empty_booleans_match_original_runtime() {
    let vm = runtime(
        r#"
        function OnDriverInit()
            assert(select('#',C4:GetVariable(C4:GetDeviceID(),4294967294))==0)
            local ok,id=C4:AddVariable('BOOL_EMPTY','','BOOL');assert(ok and id==1001)
            assert(Variables.BOOL_EMPTY=='')
            assert(select('#',C4:SetVariable('BOOL_EMPTY',''))==0)
            assert(Variables.BOOL_EMPTY=='')
            assert(select('#',C4:SetVariable('NEVER_ADDED','x'))==0)
            assert(Variables.NEVER_ADDED==nil)
            local zero=C4:AddTimer(0,'MILLISECONDS');assert(type(zero)=='number' and zero>0)
            assert(C4:KillTimer(zero)==0)
        end
    "#,
    );
    vm.lifecycle("OnDriverInit").unwrap();
    assert!(
        !vm.drain_effects()
            .iter()
            .any(|effect| matches!(effect, HostEffect::VariableChanged { variable_id: 0, .. }))
    );
}

#[test]
fn version_profile_and_lua_command_gate_match_native_shapes() {
    use c4_drivers::DriverVersionInfo;
    use std::collections::BTreeMap;
    let package = DriverPackage::from_xml(
        r#"<devicedata><config><script><![CDATA[
        C4:AllowExecute(false)
        function OnDriverInit()
            assert(select('#',C4:GetVersionInfo())==1)
            local v=C4:GetVersionInfo();local count=0
            for k,value in pairs(v)do assert(type(value)=='string');count=count+1 end
            assert(count==4 and v.version=='3.3.3.660628-res' and v.buildtype=='')
            assert(v.builddate=='Apr  6 2023' and v.buildtime=='18:12:31')
            v.version='mutated';assert(C4:GetVersionInfo().version=='3.3.3.660628-res')
            assert(select('#',C4:AllowExecute(true))==0)
        end
        function ExecuteCommand(command,params)
            if command=='LUA_COMMANDS'then error('console fell through')end
            C4:DebugLog(command)
        end
    ]]></script></config></devicedata>"#,
        PackageLimits::default(),
    )
    .unwrap();
    let vm = DriverRuntime::new(
        &package,
        RuntimeConfig {
            version_info: DriverVersionInfo::reference_profile(),
            ..Default::default()
        },
    )
    .unwrap();
    let code = BTreeMap::from([(
        "COMMANDS".into(),
        "C4:DebugLog('allowed');C4:AllowExecute(false)".into(),
    )]);
    assert!(!vm.execute_command("LUA_COMMANDS", &code).unwrap());
    assert!(vm.drain_effects().is_empty());
    vm.lifecycle("OnDriverInit").unwrap();
    assert!(
        !vm.execute_command("LUA_COMMANDS", &BTreeMap::new())
            .unwrap()
    );
    assert!(vm.execute_command("LUA_COMMANDS", &code).unwrap());
    assert_eq!(
        vm.drain_effects(),
        vec![HostEffect::DebugLog {
            message: "allowed".into()
        }]
    );
    assert!(!vm.execute_command("LUA_COMMANDS", &code).unwrap());
    assert!(vm.execute_command("PING", &BTreeMap::new()).unwrap());
    assert_eq!(
        vm.drain_effects(),
        vec![HostEffect::DebugLog {
            message: "PING".into()
        }]
    );
}
