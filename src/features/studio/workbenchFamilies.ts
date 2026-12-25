import builtinFamilies from '../../families/builtin.json' with { type: 'json' };
import type { ComponentFamily } from '../../lib/modelComponents';
import { resolveSplit } from '../../lib/splitFamily';
import type { LocalModel } from '../../lib/models';
import type { VideoFamily } from '../../lib/videoIntent';
import type { VideoRoles } from './videoRoles';
/** Data-only family plugin (also read natively for header detection): loader, runnable pipelines, encoder/VAE file patterns, starting settings. */
/** One file of a multi-file checkpoint family (Wan 2.2 HIGH/LOW): the first declared slot is
 * the primary chain, the rest are companions resolved by manual pick or name-pair swap. */
export interface ModelSlot {id:string;primary?:boolean;namePair?:[string,string]}
export interface Family extends ComponentFamily { id:string; name:string; multiple?:number; temporalLatent?:boolean; /** Conditioning node that also carries the latent (Mage-Flow). */ encodeNode?:string; imagePrompting?:'revision'|'qwen-image-2.1'|'krea-2'|'moss-image'|'minimax-h3'; loader:string; pipelines:string[]; clipType?:string; /** One condensing node per recipe (MiniMax H3 Image): carries prompt + canvas, emits the image latent; it also IS the reference encoder when refs ride. */ condNode?:{node:string;latent:number}; /** Two-encoder families (Flux.1, SD3): slot 2 is picked by its filename pattern. */ clip?:{loader:'single'|'dual';encoders?:string[]}; textEncoders?:string[]; textProjections?:string[]; vaes?:string[]; audioVaes?:string[]; defaults?:{width:number;height:number;steps:number;cfg:number;sampler:string;scheduler:string}; sigmas?:number[]; loraFamily?:string; /** Video families: native fps/seconds, fixed fps (H3 is 24), Wan's high→low file-name pair. */ video?:VideoRoles&{fps:number;seconds:number;fixedFps?:boolean;modelSlots?:ModelSlot[];/** The intent/graph family this catalog family runs as (LTX 2.5 runs as ltx-2 with a single-file text encoder). */intentFamily?:VideoFamily}; /** Per-variant recipe points (HyperFlow Flash). */ ggufLoader?:string; safetensorsLoader?:string; videoSigmaNode?:string; fixedSampler?:string; stepChoices?:number[]; variants?: { id: string; fileMatch: string[]; defaults: Partial<{ steps: number; cfg: number; sampler: string; scheduler: string }>; evidence?: string; note?: string }[]; defaultsNote?:string; /** Checkpoint families that also run from separate files: what replaces their fields then. */ split?:Partial<Family> }
export const families=new Map((builtinFamilies as Family[]).map(f=>[f.id,f]));
/** The family of a listed file, in the form that file runs: a checkpoint, or its separate-files recipe. */
export const familyOfModel=(m?:LocalModel)=>resolveSplit(m?.family?families.get(m.family):undefined,m);
