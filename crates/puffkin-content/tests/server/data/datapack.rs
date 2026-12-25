use puffkin_core::command::context::command_chain::ERROR_COMMAND_LIMIT_REACHED;
use puffkin_core::data::datapack::FunctionRunError;

#[tokio::test]
async fn fans_out_through_dispatcher_and_hits_the_command_chain_limit() {
    let world_dir = tempfile::tempdir().expect("tempdir");
    let server = crate::test_support::server(&world_dir)
        .await
        .expect("the test server must start");

    // Fan-out under the depth cap: each level spends its budget on leaf lines
    // before the recursive call, so the command budget trips first.
    let mut lines = vec!["say leaf".to_string(); 1024];
    lines.push("function test:fanout".to_string());
    server
        .datapack_manager
        .functions
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert("test:fanout".to_string(), lines.into());

    let source = puffkin_core::command::CommandSender::Console.into_source(&server);
    let error = server
        .datapack_manager
        .execute_function(&server, &source, "test:fanout")
        .expect_err("a chain this wide must be stopped by the command budget");
    assert_eq!(
        error,
        FunctionRunError::ChainStopped(Box::new(
            ERROR_COMMAND_LIMIT_REACHED.create_without_context()
        ))
    );
}

#[tokio::test]
async fn recurse_through_dispatcher_and_hit_the_depth_limit() {
    let world_dir = tempfile::tempdir().expect("tempdir");
    let server = crate::test_support::server(&world_dir)
        .await
        .expect("the test server must start");

    server
        .datapack_manager
        .functions
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(
            "test:self".to_string(),
            vec!["function test:self".to_string()].into(),
        );

    let source = puffkin_core::command::CommandSender::Console.into_source(&server);
    let error = server
        .datapack_manager
        .execute_function(&server, &source, "test:self")
        .expect_err("self-recursion must be stopped by the depth limit");
    assert_eq!(error, FunctionRunError::ChainLimitExceeded);
}

#[tokio::test]
async fn functions_report_what_they_return() {
    use puffkin_core::command::context::command_source::{
        ResultValueTaker, ReturnValue, ReturnValueCallable,
    };
    use puffkin_core::command::errors::command_syntax_error::CommandSyntaxError;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Recorder(Mutex<Vec<ReturnValue>>);

    impl ReturnValueCallable for Recorder {
        fn call(&self, value: ReturnValue) -> Result<(), CommandSyntaxError> {
            self.0.lock().unwrap().push(value);
            Ok(())
        }
    }

    let world_dir = tempfile::tempdir().expect("tempdir");
    let server = crate::test_support::server(&world_dir)
        .await
        .expect("the test server must start");
    for (name, lines) in [
        ("test:value", vec!["return 7", "return 8"]),
        ("test:none", vec!["say x"]),
        ("test:fail", vec!["return fail", "return 1"]),
        ("test:run", vec!["return run function test:value"]),
        ("test:run_none", vec!["return run function test:none"]),
        (
            "test:run_no_source",
            vec!["return run execute if entity @e[type=pig] run say x"],
        ),
        ("test:macro", vec!["$return $(value)"]),
    ] {
        server
            .datapack_manager
            .functions
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                name.to_string(),
                lines.into_iter().map(str::to_string).collect(),
            );
    }

    for (command, expected) in [
        ("function test:value", vec![ReturnValue::Success(7)]),
        ("function test:none", vec![]),
        ("function test:fail", vec![ReturnValue::Failure]),
        ("function test:run", vec![ReturnValue::Success(7)]),
        ("function test:run_none", vec![ReturnValue::Failure]),
        ("function test:run_no_source", vec![ReturnValue::Failure]),
        (
            "function test:macro {value:4}",
            vec![ReturnValue::Success(4)],
        ),
        ("function test:macro", vec![ReturnValue::Failure]),
    ] {
        let recorder = Arc::new(Recorder::default());
        let source = puffkin_core::command::CommandSender::Console
            .into_source(&server)
            .with_command_result_taker(ResultValueTaker(vec![recorder.clone()]));
        // A failed command reports through the recorder as well.
        let _ = server
            .command_dispatcher
            .load()
            .execute_input(command, &source);
        assert_eq!(*recorder.0.lock().unwrap(), expected, "{command}");
    }
}
