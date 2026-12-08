"use strict";
const assert=require("node:assert/strict");
const fs=require("node:fs");
const vm=require("node:vm");
const path=require("node:path");
const elements=new Map();
function element(){
    return {value:"",checked:false,disabled:false,textContent:"",children:[],append(x){this.children.push(x);},add(x){this.children.push(x);},replaceChildren(...x){this.children=x;},click(){this.clicked=true;}};
}
const get=id=>{if(!elements.has(id))elements.set(id,element());return elements.get(id);};
const tasks=[{task_id:"a",payload_sha256:"ha",response:{status:"resolved"},question:{},evidence:[]},{task_id:"b",payload_sha256:"hb",response:{status:"abstained"},question:{},evidence:[]}];
get("review-data").textContent=JSON.stringify({packet_sha256:"packet",packet:{tasks,instructions:[]}});
let exported;
const context=vm.createContext({document:{getElementById:get,createElement:element},window:{confirm:()=>true},Option:function(text,value){this.text=text;this.value=value;},Blob:class{constructor(parts){exported=JSON.parse(parts.join(""));}},URL:{createObjectURL:()=>"blob:fixture",revokeObjectURL(){}},setTimeout:()=>{}});
vm.runInContext(fs.readFileSync(path.join(__dirname,"../scripts/v9_9_3_review_console_c148.js"),"utf8"),context);
const run=code=>vm.runInContext(code,context);
assert.equal(get("complete").disabled,true);
run("go(0.5)");assert.equal(run("index"),0);assert.match(get("message").textContent,/valid question/);
run("exportReview(true)");assert.equal(exported,undefined);
get("support").value="supported";get("rationale").value="Reviewed fixture evidence";
run("save()");assert.equal(run("index"),1);assert.equal(run("rows.size"),1);
get("support").value="supported";get("rationale").value="Invalid label for abstention";
run("save()");assert.equal(run("rows.size"),1);
get("support").value="not_applicable";get("rationale").value="Response was unresolved";
run("save()");assert.equal(run("rows.size"),2);
run("exportReview(false)");assert.equal(exported.human_review_attested,false);assert.equal(exported.rows.length,2);
get("reviewer").value="fixture";get("attest").checked=true;run("refresh()");assert.equal(get("complete").disabled,false);
run("exportReview(true)");assert.equal(exported.human_review_attested,true);assert.equal(exported.packet_sha256,"packet");
(async()=>{const stale={...exported,packet_sha256:"wrong"};await run("resume")({size:100,text:async()=>JSON.stringify(stale)});assert.match(get("message").textContent,/different packet/);const dupe={...exported,rows:[exported.rows[0],exported.rows[0]]};await run("resume")({size:100,text:async()=>JSON.stringify(dupe)});assert.match(get("message").textContent,/duplicate/);await run("resume")({size:100,text:async()=>JSON.stringify(exported)});assert.equal(get("attest").checked,false);assert.equal(get("complete").disabled,true);console.log("C148 review console interaction controls passed (mock DOM; no browser).");})().catch(error=>{console.error(error);process.exitCode=1;});
