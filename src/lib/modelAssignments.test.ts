import {afterEach,expect,test} from 'vitest';
import {assignCompanion,clearCompanion,liveAssignment,readAssignments} from './modelAssignments';
import type {LocalModel} from './models';

afterEach(()=>localStorage.clear());
const file=(category:string,name:string):LocalModel=>({category,name,path:'/m/'+name,size:1,info:null});

test('an assignment is per model, survives a reread, and is cleared per slot',()=>{
 assignCompanion('/m/krea','textEncoders','enc.safetensors');assignCompanion('/m/krea','vaes','vae.safetensors');assignCompanion('/m/other','vaes','other.safetensors');
 expect(readAssignments()['/m/krea']).toEqual({textEncoders:'enc.safetensors',vaes:'vae.safetensors'});
 clearCompanion('/m/krea','vaes');expect(readAssignments()['/m/krea']).toEqual({textEncoders:'enc.safetensors'});
 clearCompanion('/m/krea','textEncoders');expect(readAssignments()['/m/krea']).toBeUndefined();expect(readAssignments()['/m/other']).toEqual({vaes:'other.safetensors'});
});

test('only files still scanned in the folder the slot reads are honoured',()=>{
 assignCompanion('/m/krea','textEncoders','enc.safetensors');assignCompanion('/m/krea','vaes','enc.safetensors');
 expect(liveAssignment({path:'/m/krea'},[file('text_encoders','enc.safetensors')])).toEqual({textEncoders:'enc.safetensors'});
 expect(liveAssignment({path:'/m/krea'},[file('clip','enc.safetensors')])).toEqual({textEncoders:'enc.safetensors'});
 expect(liveAssignment({path:'/m/krea'},[])).toEqual({});
 expect(liveAssignment({path:'/m/unknown'},[file('text_encoders','enc.safetensors')])).toEqual({});
});

test('corrupt or foreign stored values fall back to no assignments',()=>{
 for(const raw of ['[]','{"/m/a":{"loras":"x"}}','{"/m/a":{"vaes":""}}','{"/m/a":"x"}','not json']){
  localStorage.setItem('deas.pref.models.assignments',raw);expect(readAssignments()).toEqual({});
 }
});
