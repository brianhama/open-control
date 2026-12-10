use c4_drivers::{DriverPackage, DriverRuntime, HostEffect, PackageLimits, RuntimeConfig};

fn runtime(source: &str) -> DriverRuntime {
    let source = source.replace("]]>", "]]]]><![CDATA[>");
    let package = DriverPackage::from_xml(
        &format!("<devicedata><config><script><![CDATA[{source}]]></script></config></devicedata>"),
        PackageLimits::default(),
    )
    .unwrap();
    let vm = DriverRuntime::new(&package, RuntimeConfig::default()).unwrap();
    // Scheduling uses max(elapsed monotonic time, injected time). Put probes
    // comfortably beyond real setup time so their exact deadlines are stable.
    vm.poll_timers_at(10_000).unwrap();
    vm.lifecycle("OnDriverLateInit").unwrap();
    vm.drain_effects();
    vm
}

fn messages(vm: &DriverRuntime) -> Vec<String> {
    vm.drain_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            HostEffect::DebugLog { message } => Some(message),
            _ => None,
        })
        .collect()
}

#[test]
fn modern_timers_preserve_identity_argument_counts_and_independent_legacy_dispatch() {
    let vm = runtime(
        r#"
        function OnDriverLateInit()
            by_timer = {}
            once = C4:SetTimer(250, function(...)
                assert(select('#', ...) == 1)
                local timer = ...
                assert(rawequal(timer, once) and by_timer[timer] == 'identity')
                assert(select('#', timer:Cancel()) == 0)
                assert(select('#', timer:Cancel()) == 0)
                print('once')
            end)
            assert(type(once) == 'userdata')
            by_timer[once] = 'identity'
            legacy = C4:AddTimer(300, 'MILLISECONDS')
        end
        function OnTimerExpired(id)
            assert(id == legacy)
            print('legacy')
        end
    "#,
    );
    assert_eq!(vm.poll_timers_at(10_249).unwrap(), 0);
    assert_eq!(vm.poll_timers_at(10_250).unwrap(), 1);
    assert_eq!(vm.poll_timers_at(10_300).unwrap(), 1);
    assert_eq!(vm.poll_timers_at(20_000).unwrap(), 0);
    assert_eq!(messages(&vm), ["once", "legacy"]);
}

#[test]
fn modern_repeats_coalesce_backlog_without_drifting_and_cancel_in_callback() {
    let vm = runtime(
        r#"
        function OnDriverLateInit()
            count = 0
            repeating = C4:SetTimer(250, function(...)
                assert(select('#', ...) == 2)
                local timer, skips = ...
                assert(rawequal(timer, repeating))
                count = count + 1
                print(tostring(skips))
                if count == 3 then timer:Cancel() end
            end, true)
        end
        function OnTimerExpired() error('modern timer used legacy callback') end
    "#,
    );
    assert_eq!(vm.poll_timers_at(10_600).unwrap(), 1);
    assert_eq!(messages(&vm), ["1"]);
    assert_eq!(vm.poll_timers_at(10_749).unwrap(), 0);
    assert_eq!(vm.poll_timers_at(10_750).unwrap(), 1);
    assert_eq!(messages(&vm), ["0"]);
    assert_eq!(vm.poll_timers_at(20_000).unwrap(), 1);
    assert_eq!(messages(&vm), ["36"]);
    assert_eq!(vm.poll_timers_at(30_000).unwrap(), 0);
}

#[test]
fn cancellation_removes_ready_callbacks_and_callbacks_can_schedule_new_timers() {
    let vm = runtime(
        r#"
        function OnDriverLateInit()
            C4:SetTimer(100, function()
                other:Cancel()
                C4:SetTimer(50, function() print('child') end)
                print('parent')
            end)
            other = C4:SetTimer(100, function() error('canceled due timer ran') end)
            local canceled = C4:SetTimer(1, function() error('canceled timer ran') end, true)
            canceled:Cancel()
        end
    "#,
    );
    assert_eq!(vm.poll_timers_at(10_500).unwrap(), 1);
    assert_eq!(messages(&vm), ["parent"]);
    assert_eq!(vm.poll_timers_at(10_549).unwrap(), 0);
    assert_eq!(vm.poll_timers_at(10_550).unwrap(), 1);
    assert_eq!(messages(&vm), ["child"]);
}

#[test]
fn callback_errors_are_reported_without_replay_or_blocking_other_due_timers() {
    let vm = runtime(
        r#"
        function OnDriverLateInit()
            once = C4:SetTimer(100, function() error('once failure') end)
            C4:SetTimer(100, function() print('after failure') end)
            repeating = C4:SetTimer(200, function(timer)
                if first then timer:Cancel(); print('recovered')
                else first = true; error('repeat failure') end
            end, true)
        end
    "#,
    );
    assert_eq!(vm.poll_timers_at(10_100).unwrap(), 2);
    let effects = vm.drain_effects();
    assert!(
        matches!(&effects[0], HostEffect::ErrorLog { message } if message.contains("once failure"))
    );
    assert!(matches!(&effects[1], HostEffect::DebugLog { message } if message == "after failure"));
    assert_eq!(vm.poll_timers_at(10_100).unwrap(), 0);
    assert_eq!(vm.poll_timers_at(10_600).unwrap(), 1);
    assert!(
        matches!(&vm.drain_effects()[0], HostEffect::ErrorLog { message } if message.contains("repeat failure"))
    );
    assert_eq!(vm.poll_timers_at(10_600).unwrap(), 0);
    assert_eq!(vm.poll_timers_at(10_800).unwrap(), 1);
    assert_eq!(messages(&vm), ["recovered"]);
}
