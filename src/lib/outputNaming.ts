export const namingStages = ['spatial','latent','regenerate','model','resize','relay','rtx'] as const;
export type NamingStage = typeof namingStages[number];
export type NamingPrefs = Partial<Record<NamingStage, boolean>>;
export const isNamingPrefs = (v: unknown): v is NamingPrefs => !!v && typeof v === 'object' && !Array.isArray(v)
  && Object.entries(v).every(([k,b]) => namingStages.some(x => x === k) && typeof b === 'boolean');

export function namingOptions(prefs?: NamingPrefs) {
  const nameStages = namingStages.filter(key => prefs?.[key]);
  return nameStages.length ? { nameStages } : {};
}

/** Replace just the leaf. The scene cannot redirect Studio to another directory. */
export function movieOutput(prefix: string | null, stem: string | undefined, seed: number) {
  if (!prefix || !stem) return prefix;
  const leaf = stem.replaceAll('%seed%', String(seed));
  const result = prefix.slice(0, prefix.lastIndexOf('/') + 1) + leaf;
  return /^[a-z0-9_-]+$/i.test(leaf) && safeOutputPrefix(result) ? result : null;
}

export const defaultOutputNaming='%type%/%date_yyyy-mm-dd%/%time%-%seed%-%model%';

/** Names use only `-` separators: the retired underscore date token upgrades in place, the rest of a user template stays. */
export const outputNamingTemplate=(value?:string)=>value?.replaceAll('%date_yyyy_mm_dd%','%date_yyyy-mm-dd%')??defaultOutputNaming;

/** Resolved prefixes only: no backend %-expansion, traversal or Windows device paths. Mirrored in jobs.rs. */
export function safeOutputPrefix(value:unknown):value is string {
 return typeof value==='string'&&value.length<=512&&value.slice(0,Math.max(0,value.lastIndexOf('/'))).length<=255&&value.split('/').every(p=>
  p.length>0&&p.length<=180&&/^[A-Za-z0-9_.-]+$/.test(p)&&p!=='.'&&p!=='..'&&!p.endsWith('.')&&!/^(con|prn|aux|nul|com[0-9]|lpt[0-9])(?:\.|$)/i.test(p));
}

/** Snapshot local submission time and actual seed/model before handing an immutable intent to native. */
export function outputPrefix(template:string,context:{type:'image'|'video'|'audio';seed:number;model:string},now=new Date()):string|null {
 if(template.length>512)return null;
 const pad=(n:number)=>String(n).padStart(2,'0');
 const model=context.model.split(/[\\/]/).pop()!.replace(/\.[^.]+$/,'').replace(/[^A-Za-z0-9-]+/g,'-').slice(0,120).replace(/^-+|-+$/g,'')||'model';
 const values:Record<string,string>={type:context.type,seed:String(context.seed),model,
  'date_yyyy-mm-dd':`${now.getFullYear()}-${pad(now.getMonth()+1)}-${pad(now.getDate())}`,
  time:`${pad(now.getHours())}-${pad(now.getMinutes())}-${pad(now.getSeconds())}`};
 const resolved='raw/'+template.replace(/%([^%]+)%/g,(token,key:string)=>values[key]??token);
 return safeOutputPrefix(resolved)?resolved:null;
}
