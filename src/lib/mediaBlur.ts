import { useSyncExternalStore } from 'react';
import { isBoolean, readPref, writePref } from './preferences';

/** Privacy blur for media previews (L-06 M6, default OFF): one remembered choice shared live by every media browser. */
const KEY='media.privacyBlur';
const listeners=new Set<()=>void>();
const current=()=>readPref(KEY,false,isBoolean);
export function setPrivacyBlur(next:boolean){writePref(KEY,next);listeners.forEach(l=>l());}
export function usePrivacyBlur(){
 return useSyncExternalStore(listener=>{listeners.add(listener);return()=>{listeners.delete(listener);};},current,current);
}
