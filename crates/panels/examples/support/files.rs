use aurora_host::FakeHost;
use aurora_panels::FileEditor;
use gpui_kit::{App,Window,AnyView,AppContext,EmptyView};
use serde_json::{Value,json};
use std::{cell::RefCell,sync::Arc};

pub const ROOT:&str="D:\\demo\\orbit";
fn row(parent:&str,name:&str,dir:bool)->Value{
    json!({"name":name,"path":format!("{parent}\\{name}"),"is_file":!dir,"is_dir":dir})
}
pub fn register(host:&Arc<FakeHost>,count:usize){
    host.answer("start_fs_watcher",Value::Null)
        .answer("git_is_repository",json!(true))
        .answer("git_get_status",json!({"staged":[{"path":"docs/notes.md","status":"added"}],"unstaged":[{"path":"src/main.rs","status":"modified"},{"path":"README.md","status":"modified"}],"conflicted":[],"untracked":[{"path":"preview.png","status":"untracked"}]}))
        .answer_with("read_directory",move |args|{
            let path=args["path"].as_str().unwrap();
            let mut rows=vec![];
            if path==ROOT {
                rows.extend(["docs","examples","scripts","src","tests"].map(|name|row(path,name,true)));
                rows.extend([".gitignore","CHANGELOG.md","Cargo.lock","Cargo.toml","preview.png","README.md","rustfmt.toml"].map(|name|row(path,name,false)));
            }else if path.ends_with("src"){
                rows.extend(["commands.rs","layout.rs","main.rs","model.rs","view.rs"].map(|name|row(path,name,false)));
            }else if path.ends_with("examples"){
                // Deep and long: what a real project has.
                rows.extend(["window","words"].map(|name|row(path,name,true)));
            }else if path.ends_with("window"){
                rows.push(row(path,"components",true));
                rows.push(row(path,"index.html",false));
            }else if path.ends_with("components"){
                rows.extend(["answer-box","node_modules"].map(|name|row(path,name,true)));
                rows.extend(["package.json","a-very-long-component-name-that-does-not-fit-in-a-narrow-side-panel.test.tsx"].map(|name|row(path,name,false)));
            }else if path.ends_with("answer-box"){
                rows.extend(["AnswerBox.test.tsx","AnswerBox.tsx"].map(|name|row(path,name,false)));
            }else if path.ends_with("tests"){
                rows.extend((0..count).map(|i|row(path,&format!("case_{i:05}.rs"),false)));
            }else if path.ends_with("docs"){rows.push(row(path,"notes.md",false));}
            else if path.ends_with("scripts"){rows.push(row(path,"check.ps1",false));}
            Ok(Value::Array(rows))
        }).answer_with("explorer_list_files",move |_|{
            let mut paths=(0..count).map(|i|format!("tests/case_{i:05}.rs")).collect::<Vec<_>>();
            paths.extend(["src/main.rs","src/view.rs","README.md","docs/notes.md"].map(str::to_string));
            Ok(json!({"files":paths,"truncated":false}))
        });
}

/// Only records the handoff. This is not a file viewer.
#[derive(Default)]
pub struct Recorder(pub RefCell<Vec<(String,usize,usize)>>);
impl FileEditor for Recorder {
    fn open(&self,path:&str,line:usize,column:usize,_:&mut Window,cx:&mut App)->AnyView{
        self.0.borrow_mut().push((path.to_owned(),line,column));
        cx.new(|_|EmptyView).into()
    }
    fn closed(&self,path:&str,_:&mut App){self.0.borrow_mut().retain(|r|r.0!=path);}
}
