use seseragi_driver::{compile_module, CompileInput};

fn compile(source: &str) -> Result<(), Vec<(String, String)>> {
    compile_module(CompileInput::new("main.ssrg", "main.ssrg", source))
        .map(|_| ())
        .map_err(|artifact| {
            artifact
                .diagnostics
                .into_iter()
                .map(|diagnostic| (diagnostic.code, diagnostic.message_key))
                .collect()
        })
}

const MAIN: &str = "pub effect fn main -> Unit with Console fails ConsoleError = println \"x\"\n";

#[test]
fn every_reference_to_todo_stops_the_build() {
    let source = format!(
        "fn f -> Int = todo \"later\"\n\
         fn g x: Int -> String = if x > 0 then \"p\" else todo \"negative\"\n{MAIN}"
    );
    let todo = ("SES-T0001".to_owned(), "todo.placeholder".to_owned());
    assert_eq!(compile(&source), Err(vec![todo.clone(), todo]));
}

#[test]
fn a_local_todo_shadows_the_standard_one() {
    let source = "fn todo note: String -> Int = 1\n\
                  pub effect fn main -> Unit with Console fails ConsoleError = println $ show (todo \"x\")\n";
    assert_eq!(compile(source), Ok(()));
}

#[test]
fn random_entropy_and_signal_types_need_no_import() {
    let source = "import * as random from \"std/random\"\n\
                  import * as signals from \"std/signal\"\n\
                  fn roll -> Effect<{ random: Random }, Never, Int> = random.nextInt ()\n\
                  fn source e: Entropy -> Entropy = e\n\
                  fn twice s: Signal<Int> -> Signal<Int> = signals.map (\\n -> n * 2) s\n\
                  fn current s: MutableSignal<Int> -> MutableSignal<Int> = s\n\
                  pub effect fn main -> Unit with Console, Random fails ConsoleError = do {\n\
                  \x20 n <- roll ()\n\
                  \x20 println $ show n\n\
                  }\n";
    assert_eq!(compile(source), Ok(()));
}
