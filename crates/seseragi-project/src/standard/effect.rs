use super::*;

pub(super) fn effect_interface() -> ModuleInterface {
    let module = "std/effect";
    let clock = external_type(
        "Clock",
        "std/clock::Clock",
        "std/clock",
        "Clock",
        Vec::new(),
    );
    let duration = external_type(
        "Duration",
        "std/time::Duration",
        "std/time",
        "Duration",
        Vec::new(),
    );
    let source = |success: InterfaceType| effect(named("R"), named("E"), success);
    // A temporal control keeps the source's requirements and adds `clock`.
    let temporal = |success: InterfaceType| {
        effect(
            requirement_merge(vec![named("R"), record([required("clock", clock.clone())])]),
            named("E"),
            success,
        )
    };
    let schedule = |input: InterfaceType| named_with("Schedule", vec![input]);
    let fiber = |failure: InterfaceType, success: InterfaceType| {
        named_with("Fiber", vec![failure, success])
    };
    let fiber_exit = |failure: InterfaceType, success: InterfaceType| {
        named_with("FiberExit", vec![failure, success])
    };
    let effect_exit = |failure: InterfaceType, success: InterfaceType| {
        named_with("EffectExit", vec![failure, success])
    };
    let mut exports = vec![
        opaque_adt_type_export(module, "LoopControl", []),
        constructor_export(module, "LoopControl", "Continue", [], None),
        constructor_export(module, "LoopControl", "Break", [], None),
        effect_function_export(
            module,
            "forEachUntil",
            ["C", "R", "E", "A"],
            vec![InterfaceConstraint {
                name: "Iterable".to_owned(),
                trait_identity: Some("std/prelude::Iterable".to_owned()),
                arguments: vec![named("C"), named("A")],
            }],
            vec![
                function_type(vec![named("A")], source(named("LoopControl"))),
                named("C"),
            ],
            source(named("Unit")),
        ),
        // The prelude's `forEach`, also exported here as spec 10.11 lists it.
        {
            let mut export = function_export(
                module,
                "forEach",
                ["C", "R", "E", "A"],
                vec![InterfaceConstraint {
                    name: "Iterable".to_owned(),
                    trait_identity: Some("std/prelude::Iterable".to_owned()),
                    arguments: vec![named("C"), named("A")],
                }],
                vec![
                    function_type(vec![named("A")], source(named("Unit"))),
                    named("C"),
                ],
                source(named("Unit")),
            );
            export.symbol = "std/prelude::forEach".to_owned();
            export
        },
        type_export(module, "Fiber", 2, "opaque-type"),
        opaque_adt_type_export(module, "FiberExit", ["E", "A"]),
        constructor_export(
            module,
            "FiberExit",
            "FiberSucceeded",
            ["E", "A"],
            Some(named("A")),
        ),
        constructor_export(
            module,
            "FiberExit",
            "FiberFailed",
            ["E", "A"],
            Some(named("E")),
        ),
        constructor_export(module, "FiberExit", "FiberCancelled", ["E", "A"], None),
        type_export(module, "Parallelism", 0, "opaque-type"),
        opaque_adt_type_export(module, "ParallelismError", []),
        constructor_export(
            module,
            "ParallelismError",
            "NonPositiveParallelism",
            [],
            Some(named("Int")),
        ),
        type_export(module, "Schedule", 1, "opaque-type"),
        // Spec 10.11: a decision does not depend on the observed input type.
        opaque_adt_type_export(module, "ScheduleDecision", []),
        constructor_export(module, "ScheduleDecision", "ScheduleStop", [], None),
        constructor_export(
            module,
            "ScheduleDecision",
            "ScheduleContinue",
            [],
            Some(duration.clone()),
        ),
        opaque_adt_type_export(module, "ScheduleError", []),
        constructor_export(
            module,
            "ScheduleError",
            "NegativeRecurrences",
            [],
            Some(named("Int")),
        ),
        effect_function_export(
            module,
            "succeed",
            ["R", "E", "A"],
            Vec::new(),
            vec![named("A")],
            effect(named("R"), named("E"), named("A")),
        ),
        effect_function_export(
            module,
            "fail",
            ["R", "E", "A"],
            Vec::new(),
            vec![named("E")],
            effect(named("R"), named("E"), named("A")),
        ),
        effect_function_export(
            module,
            "die",
            [],
            Vec::new(),
            vec![named("String")],
            effect(record([]), named("Never"), named("Never")),
        ),
        effect_function_export(
            module,
            "defer",
            ["R", "E", "A"],
            Vec::new(),
            vec![function_type(vec![named("Unit")], source(named("A")))],
            source(named("A")),
        ),
        effect_function_export(
            module,
            "mapError",
            ["R", "E", "F", "A"],
            Vec::new(),
            vec![
                function_type(vec![named("E")], named("F")),
                source(named("A")),
            ],
            effect(named("R"), named("F"), named("A")),
        ),
        effect_function_export(
            module,
            "recover",
            ["R", "E", "F", "A"],
            Vec::new(),
            vec![
                function_type(vec![named("E")], effect(named("R"), named("F"), named("A"))),
                source(named("A")),
            ],
            effect(named("R"), named("F"), named("A")),
        ),
        effect_function_export(
            module,
            "provide",
            ["R", "E", "A"],
            Vec::new(),
            vec![named("R"), source(named("A"))],
            effect(record([]), named("E"), named("A")),
        ),
        effect_function_export(
            module,
            "service",
            ["R", "S"],
            Vec::new(),
            vec![function_type(vec![named("R")], named("S"))],
            effect(named("R"), named("Never"), named("S")),
        ),
        effect_function_export(
            module,
            "provideSome",
            ["R0", "R", "E", "A"],
            Vec::new(),
            vec![
                function_type(vec![named("R0")], named("R")),
                source(named("A")),
            ],
            effect(named("R0"), named("E"), named("A")),
        ),
        effect_function_export(
            module,
            "attempt",
            ["R", "E", "A"],
            Vec::new(),
            vec![source(named("A"))],
            effect(
                named("R"),
                named("Never"),
                named_with("Either", vec![named("E"), named("A")]),
            ),
        ),
        effect_function_export(
            module,
            "fromEither",
            ["E", "A"],
            Vec::new(),
            vec![named_with("Either", vec![named("E"), named("A")])],
            effect(record([]), named("E"), named("A")),
        ),
        effect_function_export(
            module,
            "fromMaybe",
            ["E", "A"],
            Vec::new(),
            vec![named("E"), named_with("Maybe", vec![named("A")])],
            effect(record([]), named("E"), named("A")),
        ),
        effect_function_export(
            module,
            "acquireRelease",
            ["R", "E", "A"],
            Vec::new(),
            vec![
                source(named("A")),
                function_type(
                    vec![named("A")],
                    effect(named("R"), named("Never"), named("Unit")),
                ),
            ],
            source(named("A")),
        ),
        opaque_adt_type_export(module, "EffectExit", ["E", "A"]),
        constructor_export(
            module,
            "EffectExit",
            "EffectSucceeded",
            ["E", "A"],
            Some(named("A")),
        ),
        constructor_export(
            module,
            "EffectExit",
            "EffectFailed",
            ["E", "A"],
            Some(named("E")),
        ),
        constructor_export(module, "EffectExit", "EffectCancelled", ["E", "A"], None),
        effect_function_export(
            module,
            "bracket",
            ["R", "E", "A", "B"],
            Vec::new(),
            vec![
                source(named("A")),
                function_type(vec![named("A")], source(named("B"))),
                function_type(
                    vec![named("A"), effect_exit(named("E"), named("B"))],
                    effect(named("R"), named("Never"), named("Unit")),
                ),
            ],
            source(named("B")),
        ),
        effect_function_export(
            module,
            "ensuring",
            ["R", "E", "A"],
            Vec::new(),
            vec![
                effect(named("R"), named("Never"), named("Unit")),
                source(named("A")),
            ],
            source(named("A")),
        ),
        effect_function_export(
            module,
            "onCancel",
            ["R", "E", "A"],
            Vec::new(),
            vec![
                effect(named("R"), named("Never"), named("Unit")),
                source(named("A")),
            ],
            source(named("A")),
        ),
        effect_function_export(
            module,
            "scoped",
            ["R", "E", "A"],
            Vec::new(),
            vec![source(named("A"))],
            source(named("A")),
        ),
        effect_function_export(
            module,
            "fork",
            ["R", "E", "A"],
            Vec::new(),
            vec![source(named("A"))],
            effect(named("R"), named("Never"), fiber(named("E"), named("A"))),
        ),
        effect_function_export(
            module,
            "await",
            ["E", "A"],
            Vec::new(),
            vec![fiber(named("E"), named("A"))],
            task(fiber_exit(named("E"), named("A"))),
        ),
        effect_function_export(
            module,
            "poll",
            ["E", "A"],
            Vec::new(),
            vec![fiber(named("E"), named("A"))],
            task(named_with(
                "Maybe",
                vec![fiber_exit(named("E"), named("A"))],
            )),
        ),
        effect_function_export(
            module,
            "join",
            ["E", "A"],
            Vec::new(),
            vec![fiber(named("E"), named("A"))],
            effect(record([]), named("E"), named("A")),
        ),
        effect_function_export(
            module,
            "interrupt",
            ["E", "A"],
            Vec::new(),
            vec![fiber(named("E"), named("A"))],
            task(named("Unit")),
        ),
        effect_function_export(
            module,
            "yieldNow",
            [],
            Vec::new(),
            vec![named("Unit")],
            task(named("Unit")),
        ),
        effect_function_export(
            module,
            "race",
            ["R", "E", "A"],
            Vec::new(),
            vec![source(named("A")), source(named("A"))],
            source(named("A")),
        ),
        effect_function_export(
            module,
            "parallel",
            ["R", "E", "A"],
            Vec::new(),
            vec![named_with("Array", vec![source(named("A"))])],
            effect(
                named("R"),
                named("E"),
                named_with("Array", vec![named("A")]),
            ),
        ),
        function_export(
            module,
            "parallelism",
            [],
            Vec::new(),
            vec![named("Int")],
            named_with(
                "Either",
                vec![named("ParallelismError"), named("Parallelism")],
            ),
        ),
        function_export(
            module,
            "unboundedParallelism",
            [],
            Vec::new(),
            vec![named("Unit")],
            named("Parallelism"),
        ),
        effect_function_export(
            module,
            "forEachParallel",
            ["C", "R", "E", "A"],
            vec![InterfaceConstraint {
                name: "Reducible".to_owned(),
                trait_identity: Some("std/prelude::Reducible".to_owned()),
                arguments: vec![named("C"), named("A")],
            }],
            vec![
                named("Parallelism"),
                function_type(
                    vec![named("A")],
                    effect(named("R"), named("E"), named("Unit")),
                ),
                named("C"),
            ],
            effect(named("R"), named("E"), named("Unit")),
        ),
        effect_function_export(
            module,
            "traverseParallel",
            ["C", "R", "E", "A", "B"],
            vec![InterfaceConstraint {
                name: "Reducible".to_owned(),
                trait_identity: Some("std/prelude::Reducible".to_owned()),
                arguments: vec![named("C"), named("A")],
            }],
            vec![
                named("Parallelism"),
                function_type(vec![named("A")], effect(named("R"), named("E"), named("B"))),
                named("C"),
            ],
            effect(
                named("R"),
                named("E"),
                named_with("Array", vec![named("B")]),
            ),
        ),
        effect_function_export(
            module,
            "timeout",
            ["R", "E", "A"],
            Vec::new(),
            vec![duration.clone(), source(named("A"))],
            temporal(named_with("Maybe", vec![named("A")])),
        ),
        effect_function_export(
            module,
            "timeoutFail",
            ["R", "E", "A"],
            Vec::new(),
            vec![named("E"), duration.clone(), source(named("A"))],
            temporal(named("A")),
        ),
        function_export(
            module,
            "schedule",
            ["A"],
            Vec::new(),
            vec![function_type(
                vec![named("Int"), named("A")],
                named("ScheduleDecision"),
            )],
            schedule(named("A")),
        ),
        function_export(
            module,
            "recurs",
            ["A"],
            Vec::new(),
            vec![named("Int")],
            named_with("Either", vec![named("ScheduleError"), schedule(named("A"))]),
        ),
        function_export(
            module,
            "spaced",
            ["A"],
            Vec::new(),
            vec![named("Int"), duration],
            named_with("Either", vec![named("ScheduleError"), schedule(named("A"))]),
        ),
        function_export(
            module,
            "whileInput",
            ["A"],
            Vec::new(),
            vec![function_type(vec![named("A")], named("Bool"))],
            schedule(named("A")),
        ),
        effect_function_export(
            module,
            "retry",
            ["R", "E", "A"],
            Vec::new(),
            vec![schedule(named("E")), source(named("A"))],
            temporal(named("A")),
        ),
        effect_function_export(
            module,
            "repeat",
            ["R", "E", "A"],
            Vec::new(),
            vec![schedule(named("A")), source(named("A"))],
            temporal(named("A")),
        ),
    ];
    standard_interface(module, std::mem::take(&mut exports))
}
