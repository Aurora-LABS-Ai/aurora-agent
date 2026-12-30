use super::{Entry, Index};
use aurora_host::Host;
use serde::Deserialize;
use serde_json::json;
use std::{collections::HashMap,sync::Arc};

#[derive(Clone)]
pub(super) struct Project { pub host:Arc<dyn Host>, pub root:String }
#[derive(Deserialize)]
struct FileList { files:Vec<String>, truncated:bool }
#[derive(Deserialize)]
struct Change {path:String,status:String}
#[derive(Deserialize)]
struct Status {staged:Vec<Change>,unstaged:Vec<Change>,untracked:Vec<Change>,conflicted:Vec<Change>}

impl Project {
    pub async fn list(&self,path:&str)->Result<Vec<Arc<Entry>>,String>{
        let data=self.host.call("read_directory",json!({"path":path,"includeHidden":true})).await?;
        let mut rows:Vec<Entry>=serde_json::from_value(data).map_err(|e|e.to_string())?;
        rows.retain(|e|e.is_dir||e.is_file);
        rows.sort_by_cached_key(|e|(!e.is_dir,e.name.to_lowercase()));
        Ok(rows.into_iter().map(Arc::new).collect())
    }
    pub async fn index(&self)->Result<(Index,bool),String>{
        let data=self.host.call("explorer_list_files",json!({"root":self.root})).await?;
        let list:FileList=serde_json::from_value(data).map_err(|e|e.to_string())?;
        Ok((Index::new(list.files),list.truncated))
    }
    pub async fn watch(&self)->Result<(),String>{
        self.host.call("start_fs_watcher",json!({"path":self.root})).await.map(drop).map_err(|why|{
            // The engine's words are the watcher's own data, for the log only.
            eprintln!("files: {} is not followed: {why}",self.root);
            "Changes made outside Aurora do not show here by themselves. Press refresh to see them.".to_owned()
        })
    }
    /// Each changed path's state, and for each folder with changes inside, the
    /// strongest of them.
    pub async fn git(&self)->Result<(HashMap<String,String>,HashMap<String,String>),String>{
        let args=json!({"workspacePath":self.root});
        let mut marks=HashMap::new();
        let mut inside:HashMap<String,String>=HashMap::new();
        if self.host.call("git_is_repository",args.clone()).await?!=true {return Ok((marks,inside));}
        let rank=|status:&str| match status {"conflicted"=>4,"deleted"=>3,"modified"=>2,"renamed"|"copied"=>1,_=>0};
        let data=self.host.call("git_get_status",args).await?;
        let state:Status=serde_json::from_value(data).map_err(|e|e.to_string())?;
        for change in state.staged.into_iter().chain(state.unstaged).chain(state.untracked).chain(state.conflicted){
            let key=change.path.replace('\\',"/");
            let mut parent=key.as_str();
            while let Some((dir,_))=parent.rsplit_once('/') {
                marks.entry(dir.to_owned()).or_insert_with(||"contains changes".to_owned());
                let held=inside.entry(dir.to_owned()).or_insert_with(||change.status.clone());
                if rank(&change.status)>rank(held) {*held=change.status.clone();}
                parent=dir;
            }
            marks.insert(key,change.status);
        }
        Ok((marks,inside))
    }
}
