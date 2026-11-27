import test from 'node:test';
import assert from 'node:assert/strict';
import {mergeTerminal,terminalText,describeTerminal,terminalLine,supportsImages,imageSelectionError} from '../src/components/terminalState.ts';
/** 저장 순서와 세션을 가진 출력 항목을 만든다. */
function entry(id, session='a') { return {id,event:{agent_id:'agent',session_id:session,at_ms:1,body:{type:'message',role:'assistant',text:'한글'}}}; }
test('저장 id 중복 제거, 같은 시각 별개 출력 유지, 최신 세션과 최근 200건',()=>{
 assert.deepEqual(mergeTerminal([entry(1)],[entry(2),entry(1)]).map(e=>e.id),[1,2]);
 assert.deepEqual(mergeTerminal([entry(1)],[entry(2,'b')]).map(e=>e.id),[2]);
 assert.equal(mergeTerminal([],Array.from({length:210},(_,i)=>entry(i))).length,200);
});
test('터미널 제어와 OSC 링크를 평문으로 바꾸고 원본은 보존',()=>{
 const text='한글\r\n\u001b[2J\u001b]8;;https://example.com\u0007링크\u0000';
 assert.equal(/[\u001b\u0007\u0000\r]/.test(terminalText(text)),false);
 assert.ok(terminalText(text).includes('한글\n'));
 const item=entry(1); item.event.body.text='가'.repeat(20000);assert.ok(terminalLine(item).includes('일부 생략'));assert.equal(item.event.body.text.length,20000);
 assert.equal(describeTerminal({type:'attachments',images:[{name:'사진.png'}]}),'첨부 이미지: 사진.png');
});
test('지원 연결과 이미지 형식·개수·합계 제한',()=>{
 assert.equal(supportsImages({config:{kind:'claude',settings:{}}}),true);
 assert.equal(supportsImages({config:{kind:'codex',settings:{codex_exec:true}}}),false);
 assert.equal(imageSelectionError([],[{type:'image/png',size:100}]),null);
 assert.ok(imageSelectionError([],[{type:'image/svg+xml',size:100}]));
 assert.ok(imageSelectionError([],Array(4).fill({type:'image/png',size:100})));
 assert.ok(imageSelectionError([],[{type:'image/png',size:3*1024*1024}]));
 assert.ok(imageSelectionError([],Array(3).fill({type:'image/png',size:2*1024*1024})));
 const encoded = Buffer.alloc(2*1024*1024).toString('base64');
 assert.equal(imageSelectionError([{data_base64:encoded}],[{type:'image/png',size:2*1024*1024}]),null);
 assert.equal(describeTerminal({type:'tool',name:'token_usage',detail:'usage json'}),'');
});
