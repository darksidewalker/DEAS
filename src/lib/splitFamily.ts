import type {LocalModel} from './models';

interface SplitFamily {id:string;loader:string;split?:object}
const forms=new WeakMap<object,unknown>();
/**
 * Checkpoint families whose recipe also runs from separate files (`split` in builtin.json, MD-07): a diffusion model in
 * `diffusion_models`/`unet` gets the family with the split fields on top, so every picker, gate and builder sees an ordinary
 * `loader: "diffusion"` family. The header or the user must say what the file is (a provider label alone does not prove the
 * separate form loads), GGUF keeps its existing refusal, and a misplaced all-in-one file stays a checkpoint.
 */
export function resolveSplit<F extends SplitFamily>(family:F|undefined,model?:Partial<Pick<LocalModel,'category'|'name'|'misplacedAllInOne'|'check'|'familyOverride'>>):F|undefined {
 if(!family?.split||!model||!['diffusion_models','unet'].includes(model.category??'')||model.misplacedAllInOne||/\.gguf$/i.test(model.name??''))return family;
 if(model.check&&!model.familyOverride&&!model.check.evidence.includes('header'))return family;
 if(!forms.has(family))forms.set(family,{...family,...family.split,loader:'diffusion',split:undefined});
 return forms.get(family) as F;
}
