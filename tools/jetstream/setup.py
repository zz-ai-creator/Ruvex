import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REVISION = "483313bba2f1dab55d95650384bb49404f6260b4"

p = Path("target/work/five")
ad = Path("target/jetstream-adapters")
if (
    subprocess.check_output(
        ["git", "-C", p / "rs", "rev-parse", "HEAD"], text=True
    ).strip()
    != REVISION
):
    raise ValueError("quickjs-rs revision mismatch")
subprocess.run(
    [
        "git",
        "-C",
        p / "rs",
        "diff",
        "--exit-code",
        "HEAD",
        "--",
        "crates/quickrs-core",
        "Cargo.lock",
    ],
    check=True,
)
# Keep the standard adapters' resident protocol intact.
sys.path.insert(0, str(HERE.parent))
from engine_adapters import prepare

prepare.OUT = ad.resolve()
prepare.prepare()
for name in ("boa", "v8", "ruvex", "quickjs_ng"):
    shutil.copyfile(
        Path("tools/engine_adapters/locks") / (name + ".lock"), ad / name / "Cargo.lock"
    )
q = ad / "rs"
q.mkdir(exist_ok=True)
(q / "src").mkdir(exist_ok=True)
shutil.copytree(p / "rs/crates/quickrs-core", q / "core", dirs_exist_ok=True)
f = q / "core/src/eval.rs"
s = f.read_text()
start = s.index("        let (program, direct_eval)", s.index("    fn eval_source("))
end = s.index("        let global = Value::Object(self.global());", start)
f.write_text(
    s
    + """
impl Context {
    pub fn bench_compile(&mut self, source:&str) -> JsResult<Value> {
        let source_type=SourceType::Script;
        let name="case.js";
        let indirect=false;
"""
    + s[start:end]
    + """        Ok(Value::Object(func))
    }
}
"""
)
(q / "Cargo.toml").write_text("""[workspace]
[workspace.package]
version="0.16.2"
edition="2021"
rust-version="1.75"
license="MIT"
description="QuickJS-RS benchmark adapter"
repository="https://github.com/zz-ai-creator/quickjs-rs"
[package]
name="measure-rs"
version="0.1.0"
edition="2024"
[dependencies]
quickrs-core={path="core"}
""")
s = (p / "rs/Cargo.lock").read_text().split("[[package]]")
(q / "Cargo.lock").write_text(
    s[0]
    + "".join(
        "[[package]]" + t
        for t in s[1:]
        if any(
            'name = "' + n + '"' in t
            for n in ["foldhash", "hashbrown", "libm", "quickrs-core"]
        )
    )
    + """[[package]]
name = "measure-rs"
version = "0.1.0"
dependencies = [
 "quickrs-core",
]
"""
)
(q / "src/main.rs").write_text("""mod common;
use quickrs_core::{context::Context,value::Value};
fn main(){common::serve(execute)}
fn execute(text:String,expected:f64){
 let mut c=Context::new();
 let t=std::time::Instant::now();
 let code=c.bench_compile(&text).unwrap();
 let global=Value::Object(c.global());
 common::measure(t,expected,|| c.call(code.clone(),global.clone(),&[]).unwrap().as_f64().unwrap());
}
""")
for name in ("boa", "v8", "ruvex", "quickjs_ng", "rs"):
    shutil.copy(HERE / "common.rs", ad / name / "src/common.rs")

# Keep instrumentation out of every timed adapter.
profile = ad / "profile"
(profile / "src").mkdir(parents=True, exist_ok=True)
for file in ("Cargo.toml", "Cargo.lock"):
    manifest = (ad / "ruvex" / file).read_text()
    (profile / file).write_text(manifest.replace("measure-ruvex", "measure-profile"))
shutil.copy(HERE / "profile.rs", profile / "src/main.rs")
