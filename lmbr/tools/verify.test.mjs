// SPDX-License-Identifier: GPL-3.0-or-later
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {inventory,sourcePath} from './verify.mjs';

test('explicit source formats, no traversal or external resources',()=>{
  for(const s of ['launcher/rdna/Cargo.lock','crates/gpu/src/test.rs','launcher/.gitignore','RDNA.md'])
    assert.equal(sourcePath(s),s);
  for(const s of ['../private.rs','crates/../private.rs','apps//app.rs','launcher/source.dll',
    'apps/code.RS','crates/.git/hidden.rs','/tmp/file.rs','crates/t/./source.rs','source.rs',
    'launcher/cache.bin','apps/src/a.rs\n','crates/foo\\path.rs','launcher/profile.ini',
    'launcher/log.csv','launcher/assets/test.ttf','apps/renderer.dxil','crates/d:/x.rs'])
    assert.throws(()=>sourcePath(s),s);
});
test('source inventory and patch hashes match',()=>{
  const {files}=inventory();
  assert(files.some(f=>f.kind==='add')&&files.some(f=>f.kind==='patch'));
});
