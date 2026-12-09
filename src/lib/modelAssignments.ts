import {useEffect,useState} from 'react';
import {readPref,writePref} from './preferences';
import type {LocalModel} from './models';

/**
 * Companion files the user picked by hand for one main model (Models page → Library → "Assign this file").
 * Keyed by the model's scanned path; values are library names as the component pickers use them.
 * A choice is advice for that model only: Generation applies it when the model is used from the
 * Models page, and a file that is no longer scanned is ignored rather than trusted.
 */
export const assignableSlots=['textEncoders','textEncoders2','vaes'] as const;
export type AssignableSlot=typeof assignableSlots[number];
export type ModelAssignment=Partial<Record<AssignableSlot,string>>;
export type ModelAssignments=Record<string,ModelAssignment>;

const KEY='models.assignments';
const EVENT='deas:model-assignments';
const LIMIT=2000;

export const isAssignableSlot=(slot:string):slot is AssignableSlot=>(assignableSlots as readonly string[]).includes(slot);
/** Library folders a slot may take a file from; matches componentFiles/componentFilesNamed. */
export const slotCategories=(slot:AssignableSlot):readonly string[]=>slot==='vaes'?['vae']:['text_encoders','clip'];

const isAssignments=(value:unknown):value is ModelAssignments=>!!value&&typeof value==='object'&&!Array.isArray(value)
 &&Object.keys(value).length<=LIMIT
 &&Object.values(value).every(entry=>!!entry&&typeof entry==='object'&&!Array.isArray(entry)
  &&Object.entries(entry).every(([slot,name])=>isAssignableSlot(slot)&&typeof name==='string'&&name.length>0&&name.length<=1024));

export function readAssignments():ModelAssignments{return readPref(KEY,{},isAssignments);}

function store(next:ModelAssignments){writePref(KEY,next);window.dispatchEvent(new Event(EVENT));}

export function assignCompanion(modelPath:string,slot:AssignableSlot,name:string){
 if(!modelPath)return;
 const all=readAssignments();store({...all,[modelPath]:{...all[modelPath],[slot]:name}});
}

export function clearCompanion(modelPath:string,slot:AssignableSlot){
 const all=readAssignments();const entry={...all[modelPath]};delete entry[slot];
 const next={...all};if(Object.keys(entry).length)next[modelPath]=entry;else delete next[modelPath];store(next);
}

/** The model's assignments whose file is still in the scanned library, in the folder the slot reads. */
export function liveAssignment(model:Pick<LocalModel,'path'>,library:readonly LocalModel[],all:ModelAssignments=readAssignments()):ModelAssignment{
 const entry=all[model.path];if(!entry)return {};
 const out:ModelAssignment={};
 for(const slot of assignableSlots){const name=entry[slot];if(name&&library.some(m=>m.name===name&&slotCategories(slot).includes(m.category)))out[slot]=name;}
 return out;
}

export function useModelAssignments():ModelAssignments{
 const [value,setValue]=useState(readAssignments);
 useEffect(()=>{const sync=()=>setValue(readAssignments());window.addEventListener(EVENT,sync);return()=>window.removeEventListener(EVENT,sync);},[]);
 return value;
}
