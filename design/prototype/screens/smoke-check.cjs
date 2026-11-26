// Lightweight syntax and render smoke check; does not replace real browser review.
const fs=require('fs'),vm=require('vm');
const html=fs.readFileSync(__dirname+'/index.html','utf8');
const script=html.match(/<script>([\s\S]*)<\/script>/)[1];
const nodes=new Map();function node(s){if(!nodes.has(s))nodes.set(s,{innerHTML:'',textContent:'',value:'0.4',classList:{add(){},remove(){},toggle(){}},showModal(){},close(){},checkValidity(){return true}});return nodes.get(s)}
const context=vm.createContext({document:{querySelector:node},setTimeout(){},location:{reload(){}},console});vm.runInContext(script,context);
for(const name of ['Overview','Today','Gold Ledger','Silver Ledger','Reference Rate Pending','Deliveries','Stock','Received & Due','Contacts','Activity history','Settings']){vm.runInContext('go('+JSON.stringify(name)+')',context);if(!node('#content').innerHTML)throw Error('Empty screen '+name)}
for(const action of ['booking()','goldSelect()','recover()','weightHistory()','settle()','docs()','cancelDocs()','receipt()','supplierReceipt()',"paymentReview('shortfall')",'createDemoKey()','revokeDemoKey()'])vm.runInContext(action,context);
vm.runInContext("received=true;issued=true;reserved=true;cancelDocs()",context);
if(!vm.runInContext('received && issued && reserved',context))throw Error('Confirmed receipt cancellation guard failed');
vm.runInContext("go('Settings')",context);
if(node('#content').innerHTML.includes('DEMO-ONLY-KEY-NOT-VALID'))throw Error('Secret preview leaked into settings');
vm.runInContext('createDemoKey()',context);
if(!vm.runInContext('apiKeyActive',context))throw Error('Demo key state lost');
console.log('PASS: script parses; 11 navigation renders and 12 dialog actions execute with mock DOM. Browser layout and event behavior remain unverified.');
