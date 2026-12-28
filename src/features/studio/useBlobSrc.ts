import { useEffect, useState } from 'react';
import { webHost } from '../../lib/host';
/** WebKitGTK media needs a blob URL; asset fetches also need connect-src permission in the app CSP. */
export function useBlobSrc(src:string|undefined,active:boolean):{url?:string;error?:string}{
 const [state,setState]=useState<{url?:string;error?:string}>({});
 useEffect(()=>{
  setState({});if(!active||!src)return;
  // The server streams with ranges: a long clip must not be loaded whole over the network first.
  if(webHost){setState({url:src});return;}
  let live=true,made='';
  fetch(src).then(r=>{if(!r.ok)throw new Error(`HTTP ${r.status}`);return r.blob();}).then(b=>{if(!live)return;made=URL.createObjectURL(b);setState({url:made});}).catch(e=>{if(live)setState({error:e instanceof Error?e.message:String(e)});});
  return()=>{live=false;if(made)URL.revokeObjectURL(made);};
 },[src,active]);
 return state;
}
