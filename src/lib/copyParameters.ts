export interface ParameterSource { positive?: string; negative?: string; steps?: number; sampler?: string; scheduler?: string; cfg?: number; seed?: number; width?: number; height?: number; model?: string; loras?: readonly { readonly name: string; readonly strength: number }[] }

const baseName=(path:string)=>{
 const base=path.split(/[\\/]/).pop()??path;
 const dot=base.lastIndexOf('.');
 return dot>0?base.slice(0,dot):base;
};
const quote=(value:string)=>/[",]/.test(value)?`"${value.replace(/\\/g,'\\\\').replace(/"/g,'\\"')}"`:value;

/** The first `parameters` entry that looks like A1111 text, verbatim (minus a trailing newline). */
export function savedParameters(raw: [string,string][]): string | null {
 for(const [key,value] of raw){
  if(key.toLowerCase()==='parameters'&&/^Steps: ?\d/m.test(value))return value.endsWith('\n')?value.slice(0,-1):value;
 }
 return null;
}

/** Rebuild A1111 `parameters` text from a parameter source, or null without a positive prompt. */
export function composeParameters(p: ParameterSource): string | null {
 if(!p.positive)return null;
 const lines=[p.positive+(p.loras??[]).map(l=>` <lora:${baseName(l.name)}:${String(l.strength)}>`).join('')];
 if(p.negative)lines.push(`Negative prompt: ${p.negative}`);
 const fields:string[]=[];
 if(p.steps!==undefined)fields.push(`Steps: ${p.steps}`);
 if(p.sampler!==undefined)fields.push(`Sampler: ${quote(p.sampler)}`);
 if(p.scheduler!==undefined)fields.push(`Schedule type: ${quote(p.scheduler)}`);
 if(p.cfg!==undefined)fields.push(`CFG scale: ${p.cfg}`);
 if(p.seed!==undefined)fields.push(`Seed: ${p.seed}`);
 if(p.width!==undefined&&p.height!==undefined)fields.push(`Size: ${p.width}x${p.height}`);
 if(p.model!==undefined)fields.push(`Model: ${quote(baseName(p.model))}`);
 if(fields.length)lines.push(fields.join(', '));
 return lines.join('\n');
}
