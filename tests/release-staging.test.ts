import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,readFileSync,writeFileSync,mkdirSync,chmodSync,cpSync,existsSync,rmSync,readdirSync} from 'node:fs';
import {delimiter,join} from 'node:path';
import {execFileSync,spawnSync} from 'node:child_process';
import {tmpdir} from 'node:os';

test('release staging rejects dirty/existing destinations and excludes stale bundles/targets',{skip:process.platform!=='linux'},()=>{
 const root=mkdtempSync(join(tmpdir(),"deas release 猫 '-"));
 try{
  cpSync(new URL('../build-linux.sh',import.meta.url),join(root,'build-linux.sh'));
  writeFileSync(join(root,'package.json'),JSON.stringify({version:'1.2.3'}));
  mkdirSync(join(root,'node_modules'));mkdirSync(join(root,'bin'));
  for(const [name,body] of Object.entries({
   npm:'exit 0',rustc:'echo rustc-mock',
   patchelf:'exit 0',
   // Records its arguments and writes the archive named after `--` when its input exists.
   '7z':`printf '%s\\n' "$*" > ../7z-args\nwhile [ "$1" != -- ]; do shift; done\n[ -f "$3" ]\nprintf sevenz > "$2"`,
   objdump:'printf "GLIBC_2.34\\n"',
   cargo:`if [ "$1" = xwin ]; then\n [ -f enable-xwin ] || exit 1\n [ "$2" != build ] || { mkdir -p "$CARGO_TARGET_DIR"/x86_64-pc-windows-msvc/release; printf windows > "$CARGO_TARGET_DIR"/x86_64-pc-windows-msvc/release/deas.exe; }\n exit 0\nfi\nprofile=release; prev=; for arg in "$@"; do [ "$prev" != --profile ] || profile=$arg; prev=$arg; done\nmkdir -p "$CARGO_TARGET_DIR"/$profile\nprintf %s "$profile" > "$CARGO_TARGET_DIR"/last-profile\nprintf binary > "$CARGO_TARGET_DIR"/$profile/deas`,
   npx:`[ ! -f fail-bundle ] || exit 1\nif [ "$2" = bundle ]; then\n [ "$*" = 'tauri bundle --target x86_64-pc-windows-msvc --bundles nsis --ci --no-sign' ]\n mkdir -p "$CARGO_TARGET_DIR"/x86_64-pc-windows-msvc/release/bundle/nsis\n printf installer > "$CARGO_TARGET_DIR"/x86_64-pc-windows-msvc/release/bundle/nsis/fresh_x64-setup.exe\nelse\n mkdir -p "$CARGO_TARGET_DIR"/release/bundle/{deb,appimage}\n printf deb > "$CARGO_TARGET_DIR"/release/bundle/deb/fresh.deb\n printf image > "$CARGO_TARGET_DIR"/release/bundle/appimage/fresh.AppImage\nfi`,
  })){const path=join(root,'bin',name);writeFileSync(path,'#!/usr/bin/env bash\nset -e\n'+body+'\n');chmodSync(path,0o755);}
  const git=(...args:string[])=>execFileSync('git',args,{cwd:root});
  git('init','-q');git('add','build-linux.sh','package.json');git('-c','user.name=Test','-c','user.email=test@example.test','commit','-qm','fixture');
  writeFileSync(join(root,'.git','info','exclude'),'bin/\nnode_modules/\nartifacts/\nsrc-tauri/\ncustom target 猫/\nfail-bundle\n');
  const run=(...args:string[])=>spawnSync('bash',[join(root,'build-linux.sh'),...args],{cwd:tmpdir(),env:{...process.env,CARGO_TARGET_DIR:join(root,'custom target 猫'),PATH:join(root,'bin')+delimiter+process.env.PATH},encoding:'utf8'});
  writeFileSync(join(root,'untracked'),'dirty');
  assert.notEqual(run('--release').status,0,'untracked sources must reject release');
  assert.equal(existsSync(join(root,'artifacts')),false,'guard runs before build');
  assert.equal(run().status,0,'plain builds permit dirty sources');
  assert.equal(readFileSync(join(root,'custom target 猫','last-profile'),'utf8'),'local','plain builds use the fast local Cargo profile');
  const defaultTarget=spawnSync('bash',[join(root,'build-linux.sh')],{cwd:tmpdir(),env:{...process.env,CARGO_TARGET_DIR:'',PATH:join(root,'bin')+delimiter+process.env.PATH},encoding:'utf8'});
  assert.equal(defaultTarget.status,0,defaultTarget.stderr);
  assert.equal(existsSync(join(root,'src-tauri/target/local/deas')),true,'unset target directory keeps the default output layout');
  rmSync(join(root,'untracked'));
  writeFileSync(join(root,'package.json'),JSON.stringify({version:'1.2.4'}));
  assert.notEqual(run('--release').status,0,'tracked changes must reject release');
  git('checkout','--','package.json');
  const deb=join(root,'custom target 猫/release/bundle/deb');mkdirSync(deb,{recursive:true});
  writeFileSync(join(deb,'stale.deb'),'stale');
  execFileSync('touch',['-t','200001010000',join(deb,'stale.deb')]);
  writeFileSync(join(root,'fail-bundle'),'fail');
  assert.notEqual(run('--release').status,0);
  const releases=join(root,'artifacts/releases');
  assert.deepEqual(readdirSync(releases),[],'failed staging is removed');
  rmSync(join(root,'fail-bundle'));
  const result=run('--release');assert.equal(result.status,0,result.stderr);
  assert.equal(readFileSync(join(root,'custom target 猫','last-profile'),'utf8'),'release','published builds keep the fully optimised release profile');
  const dest=join(releases,'v1.2.3');
  assert.deepEqual(readdirSync(dest).sort(),['BUILD-MANIFEST.json','SHA256SUMS','deas-linux-amd64','deas-linux-amd64.tar.gz','fresh.AppImage','fresh.deb']);
  // The packed copy holds exactly the raw file, without local user or group names.
  assert.match(execFileSync('tar',['-tvzf',join(dest,'deas-linux-amd64.tar.gz')],{encoding:'utf8'}),/^-rwxr-xr-x 0\/0 +6 [^\n]* deas-linux-amd64\n$/);
  assert.equal(execFileSync('tar',['-xzOf',join(dest,'deas-linux-amd64.tar.gz')],{encoding:'utf8'}),readFileSync(join(dest,'deas-linux-amd64'),'utf8'));
  const manifest=JSON.parse(readFileSync(join(dest,'BUILD-MANIFEST.json'),'utf8'));
  assert.deepEqual(manifest.targets,['x86_64-unknown-linux-gnu']);
  assert.equal(manifest.linuxDirectGlibcMinimum,'2.34','glibc floor derived from the binary');
  execFileSync('sha256sum',['-c','SHA256SUMS'],{cwd:dest});
  writeFileSync(join(dest,'user-file'),'preserve');
  assert.notEqual(run('--release').status,0);
  assert.equal(readFileSync(join(dest,'user-file'),'utf8'),'preserve');
  rmSync(dest,{recursive:true});
  writeFileSync(join(root,'enable-xwin'),'enabled');
  writeFileSync(join(root,'.git','info','exclude'),readFileSync(join(root,'.git','info','exclude'),'utf8')+'enable-xwin\n');
  const cross=run('--release');assert.equal(cross.status,0,cross.stderr);
  assert.deepEqual(JSON.parse(readFileSync(join(dest,'BUILD-MANIFEST.json'),'utf8')).targets,['x86_64-unknown-linux-gnu','x86_64-pc-windows-msvc']);
  assert.deepEqual(readdirSync(dest).sort(),['BUILD-MANIFEST.json','SHA256SUMS','deas-linux-amd64','deas-linux-amd64.tar.gz','deas-windows-amd64.7z','deas.exe','fresh.AppImage','fresh.deb'],'versioned release folder holds the raw and packed binaries');
  assert.equal(readFileSync(join(releases,'7z-args'),'utf8'),'a -t7z -mx=9 -m0=BCJ -m1=LZMA2 -bso0 -bsp0 -- deas-windows-amd64.7z deas.exe\n');
  assert.equal(existsSync(join(root,'artifacts','deas-linux-amd64-video-upscale')),false,'no loose unversioned binaries outside the versioned folder');
  execFileSync('sha256sum',['-c','SHA256SUMS'],{cwd:dest});
 }finally{rmSync(root,{recursive:true,force:true});}
});
