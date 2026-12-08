"use strict";
const data=JSON.parse(document.getElementById("review-data").textContent);
const tasks=data.packet.tasks, byId=new Map(tasks.map(t=>[t.task_id,t])), rows=new Map();
const el=id=>document.getElementById(id);
let index=0;
const labels=t=>t.response.status==="resolved"?["supported","unsupported","undetermined"]:["not_applicable"];
function validRow(row){
    const t=byId.get(row.task_id);
    return !!t&&row.payload_sha256===t.payload_sha256&&labels(t).includes(row.support)&&typeof row.rationale==="string"&&row.rationale.trim().length>=8&&row.rationale.trim().length<=2048;
}
function status(message){el("message").textContent=message;}
function refresh(){
    el("progress").max=tasks.length;el("progress").value=rows.size;
    el("progress-label").textContent=rows.size+" / "+tasks.length+" reviewed";
    el("complete").disabled=rows.size!==tasks.length||!el("reviewer").value.trim()||!el("attest").checked;
}
function pre(value){const node=document.createElement("pre");node.textContent=JSON.stringify(value,null,2);return node;}
function show(){
    const task=tasks[index], row=rows.get(task.task_id);
    el("position").max=tasks.length;el("position").value=index+1;
    el("question-title").textContent="Question "+(index+1)+" of "+tasks.length;
    el("context").replaceChildren(pre({subject:task.subject,decision_prompt:task.decision_prompt,reference_time:task.reference_time,max_evidence_age_secs:task.max_evidence_age_secs,state:task.state}));
    el("question").textContent=JSON.stringify(task.question,null,2);el("response").textContent=JSON.stringify(task.response,null,2);
    el("evidence").replaceChildren();
    for(const item of task.evidence){const node=document.createElement("article");node.append(pre(item));el("evidence").append(node);}
    el("support").replaceChildren(new Option("Choose an assessment",""));
    for(const label of labels(task)){el("support").add(new Option(label.replaceAll("_"," "),label));}
    el("support").value=row?row.support:"";el("rationale").value=row?row.rationale:"";
    el("previous").disabled=index===0;el("next").disabled=index===tasks.length-1;
    status("");refresh();
}
function dirty(){
    const saved=rows.get(tasks[index].task_id);
    return el("support").value!==(saved?saved.support:"")||el("rationale").value!==(saved?saved.rationale:"");
}
function leave(){return !dirty()||window.confirm("Discard the unsaved assessment for this question?");}
function go(i){if(Number.isInteger(i)&&i>=0&&i<tasks.length&&leave()){index=i;show();}else if(!Number.isInteger(i)||i<0||i>=tasks.length){status("Enter a valid question number.");}}
function save(){
    const t=tasks[index], row={task_id:t.task_id,payload_sha256:t.payload_sha256,support:el("support").value,rationale:el("rationale").value.trim()};
    if(!validRow(row)){status("Choose a valid assessment and enter a rationale of 8–2048 characters.");return;}
    rows.set(t.task_id,row);el("attest").checked=false;
    if(index<tasks.length-1){index++;show();}else{show();status("Assessment saved.");}
}
function exportReview(complete){
    if(dirty()){status("Save the current assessment before exporting.");return;}
    const reviewer=el("reviewer").value.trim();
    if(complete&&(rows.size!==tasks.length||!reviewer||!el("attest").checked)){status("Complete every task and explicitly attest your review.");return;}
    const value={schema:1,packet_sha256:data.packet_sha256,reviewer_id:reviewer||null,human_review_attested:complete,rows:tasks.filter(t=>rows.has(t.task_id)).map(t=>rows.get(t.task_id))};
    const url=URL.createObjectURL(new Blob([JSON.stringify(value,null,2)+"\n"],{type:"application/json"}));
    const a=document.createElement("a");a.href=url;a.download=complete?"alr-support-review.json":"alr-support-review-checkpoint.json";a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);
}
async function resume(file){
    if(!file)return;
    try{
        if(file.size>8*1024*1024)throw Error("File exceeds the checkpoint size limit.");
        const value=JSON.parse(await file.text());
        if(value.schema!==1||value.packet_sha256!==data.packet_sha256||!Array.isArray(value.rows)||value.rows.length>tasks.length)throw Error("Checkpoint belongs to a different packet.");
        const loaded=new Map();
        for(const row of value.rows){
            if(!row||!validRow(row)||loaded.has(row.task_id))throw Error("Invalid or duplicate assessment.");
            loaded.set(row.task_id,{task_id:row.task_id,payload_sha256:row.payload_sha256,support:row.support,rationale:row.rationale});
        }
        if(!window.confirm("Replace the current in-memory review with this checkpoint?"))return;
        rows.clear();for(const [key,row] of loaded)rows.set(key,row);
        el("reviewer").value=typeof value.reviewer_id==="string"?value.reviewer_id.slice(0,200):"";el("attest").checked=false;
        const pending=tasks.findIndex(t=>!rows.has(t.task_id));index=pending<0?0:pending;show();status("Checkpoint imported. Attestation must be given again.");
    }catch(error){status(error.message);}
    finally{el("import").value="";}
}
for(const instruction of data.packet.instructions){const li=document.createElement("li");li.textContent=instruction;el("instructions").append(li);}
el("previous").onclick=()=>go(index-1);el("next").onclick=()=>go(index+1);
el("pending").onclick=()=>{const i=tasks.findIndex(t=>!rows.has(t.task_id));if(i>=0)go(i);else status("All tasks reviewed.");};
el("jump").onclick=()=>go(Number(el("position").value)-1);el("save").onclick=save;
el("checkpoint").onclick=()=>exportReview(false);el("complete").onclick=()=>exportReview(true);
el("import").onchange=event=>resume(event.target.files[0]);
el("reviewer").oninput=()=>{el("attest").checked=false;refresh();};el("attest").onchange=refresh;
el("support").onchange=()=>{el("attest").checked=false;refresh();};el("rationale").oninput=()=>{el("attest").checked=false;refresh();};
show();
