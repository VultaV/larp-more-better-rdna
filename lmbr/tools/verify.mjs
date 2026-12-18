// SPDX-License-Identifier: GPL-3.0-or-later
// Replay only source changes into a temporary Git index. The upstream checkout,
// worktree, object store and index remain read-only. No network or game data.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {lstatSync,readFileSync,writeFileSync,readdirSync,realpathSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname,resolve,relative,join,sep,delimiter} from 'node:path';
import {fileURLToPath} from 'node:url';

const root=dirname(dirname(fileURLToPath(import.meta.url)));
const base='862f596cfdfa64e048322106a8caba3ae2083d05';
const baseTree='693b2f17ba27d39ee86eeb916d29d540b3c4ea3e';
const sha=buf=>createHash('sha256').update(buf).digest('hex');
const read=file=>readFileSync(join(root,file));
const clean=Object.fromEntries(Object.entries(process.env).filter(([key])=>!/^GIT_/i.test(key)));
const env={...clean,GIT_OPTIONAL_LOCKS:'0',GIT_NO_LAZY_FETCH:'1',GIT_NO_REPLACE_OBJECTS:'1',GIT_TERMINAL_PROMPT:'0'};
const run=(cwd,args,input,extra={})=>execFileSync('git',['-c','core.autocrlf=false','-c','core.fsmonitor=false',
  '--no-pager',...args],{cwd,env:{...env,...extra},input,windowsHide:true,stdio:['pipe','pipe','pipe'],maxBuffer:8*1024*1024});
const one=(cwd,args)=>run(cwd,args).toString('utf8').trim();
export function sourcePath(p){
  assert(typeof p==='string'&&/^(?:apps|crates|launcher)\/[A-Za-z0-9_./-]+$|^RDNA\.md$/.test(p));
  assert(p.split('/').every(k=>/^(?:[a-zA-Z0-9_][a-zA-Z0-9_.-]*|\.gitignore)$/.test(k)&&!k.endsWith('.')));
  assert(/\.rs$|^RDNA\.md$|^launcher\/(?:\.gitignore|rdna\/(?:Cargo\.(?:toml|lock)|verify-inputs\.ps1|README\.md))$/.test(p));
  return p;
}
function list(dir){
  const paths=[];
  for(const f of readdirSync(dir,{withFileTypes:true})){
    const p=join(dir,f.name);
    if(f.isDirectory())paths.push(...list(p));
    else {assert(f.isFile(),'Unexpected link or device');paths.push(relative(join(root,'source'),p).split(sep).join('/'))}
  }
  return paths.sort();
}
export function inventory(){
  const m=JSON.parse(read('upstream.json'));
  assert.equal(m.base,base);assert.equal(m.baseTree,baseTree);
  for(const id of [m.source,m.tree])assert(/^[0-9a-f]{40}$/.test(id));
  const seen=new Set();
  for(const {path,sha256,kind} of m.files){
    sourcePath(path);assert(!seen.has(path.toLowerCase()));seen.add(path.toLowerCase());
    assert(['patch','add'].includes(kind)&&/^[0-9a-f]{64}$/.test(sha256));
    if(kind==='add')assert.equal(sha(read('source/'+path)),sha256,path);
  }
  assert.deepEqual(list(join(root,'source')),m.files.filter(f=>f.kind==='add').map(f=>f.path).sort());
  assert.equal(sha(read('changes.patch')),m.patch);
  return m;
}
export function replay(upstream,out){
  const m=inventory();
  const from=realpathSync(upstream);
  assert.equal(one(from,['rev-parse','--verify',base+'^{tree}']),baseTree);
  const objects=realpathSync(one(from,['rev-parse','--path-format=absolute','--git-path','objects']));
  assert(!objects.includes(delimiter));
  const parent=realpathSync(tmpdir()),dir=mkdtempSync(join(parent,'rdna-check-'));
  try{
    run(dir,['init','--quiet','--object-format=sha1','--template=']);
    const git=(args,input)=>run(dir,args,input,{GIT_ALTERNATE_OBJECT_DIRECTORIES:objects});
    git(['read-tree',baseTree]);
    git(['apply','--cached','--whitespace=error','-'],read('changes.patch'));
    for(const f of m.files.filter(f=>f.kind==='add')){
      const blob=git(['hash-object','-w','--stdin'],read('source/'+f.path)).toString().trim();
      git(['update-index','--add','--cacheinfo','100644,'+blob+','+f.path]);
    }
    const tree=git(['write-tree']).toString().trim();
    assert.equal(tree,m.tree,'Unexpected reconstructed source tree');
    const diff=git(['diff','--name-status','-z','--no-renames',baseTree,tree]).toString().split('\0');
    assert.deepEqual(diff,m.files.flatMap(f=>[f.kind==='add'?'A':'M',f.path]).concat(''));
    for(const f of m.files)assert.equal(sha(git(['cat-file','blob',tree+':'+f.path])),f.sha256,f.path);
    git(['diff','--check',baseTree,tree]);
    if(out){
      const patch=git(['diff','--no-color','--full-index','--no-textconv','--no-ext-diff','--no-renames',baseTree,tree]);
      assert(!patch.includes('GIT binary patch'));
      writeFileSync(resolve(out),patch,{flag:'wx'});
    }
    return tree;
  }finally{
    assert(dirname(dir)===parent&&realpathSync(dir)===dir&&lstatSync(dir).isDirectory());
    rmSync(dir,{recursive:true,force:false});
  }
}
if(process.argv[1] && realpathSync(process.argv[1])===realpathSync(fileURLToPath(import.meta.url))){
  const [repo,opt,out,...more]=process.argv.slice(2);
  assert(repo&&(!opt||opt==='--patch'&&out)&&!more.length,'Usage: node tools/verify.mjs UPSTREAM [--patch NEW_FILE]');
  console.log('Verified source tree',replay(repo,out));
}
