use std::sync::Arc;
use aurora_host::FakeHost;
use serde_json::json;

pub fn register(host:&Arc<FakeHost>,count:usize){
    let labels=["Check release notes","Review keyboard navigation","Inspect the file tree","Compare the changelog","Verify the build","Check the links"];
    let stamp=(time::OffsetDateTime::now_utc().unix_timestamp_nanos()/1_000_000) as i64;
    let agents=(0..count).map(|i|{
        let title=labels[i%labels.len()];
        let status=match i {0|1=>"running",4=>"failed",5=>"killed",_=>"completed"};
        json!({"agentId":format!("child-{i}"),"name":title,"status":status,"description":title,"parentThreadId":"release",
            "agentType":"reviewer","model":"Local demo","turnId":format!("turn-{i}"),"startedAtMs":stamp-74000,
            "endedAtMs":if i<2{None}else{Some(stamp-23000)},"contextTokens":4200,"usage":{"toolCalls":3},
            "error":if i==4{Some("No build output was found.")}else{None},"result":if status=="completed"{Some(if i==2{"The tree opens only the folders you expand."}else{"All four changes are listed."})}else{None}})
    }).collect::<Vec<_>>();
    host.answer("agent_subagent_list",json!(agents)).answer("agent_subagent_kill",json!(true));
    host.answer_with("subagent_thread_load",move |args|{
        let id=args["agentId"].as_str().unwrap().trim_start_matches("child-").parse::<usize>().unwrap();
        let at=time::OffsetDateTime::from_unix_timestamp((stamp-40000)/1000).unwrap().format(&time::format_description::well_known::Rfc3339).unwrap();
        Ok(json!({"messages":[{"role":"user","content":labels[id%labels.len()],"id":"brief","timestamp":at},
            {"role":"assistant","content":"","thinking":"Compare each change with its entry in the release notes.","id":"work","timestamp":at,
             "tool_calls":[{"id":"read","name":"file_read","arguments":"{\"path\":[\"CHANGELOG.md\"]}","result":"Four changes"},
             {"id":"check","name":"grep","arguments":"{\"pattern\":\"Release\"}","result":"Found the release section"},
             {"id":"ask","name":"message_parent","arguments":"{\"kind\":\"question\",\"message\":\"Should I include the migration notes?\"}","result":"Sent"}]}]}))
    });
}
