import { expect, test } from 'vitest';
import { activeWildcards, changedOptions, postCategoryFunctions, postCategoryOrder } from './dockBadges';
import { defaultOptions } from './OptionsPanel';
import { defaultTve } from './TvePostControls';
import { defaultWildcard } from '../../lib/wildcard';

test('options count only fields that differ from defaults; absent older fields are default',()=>{
 expect(changedOptions(defaultOptions)).toEqual([]);
 expect(changedOptions({attention:'',vae:'full',tile:512,cache:'',threshold:0.05,compile:''})).toEqual([]);
 expect(changedOptions({...defaultOptions,vae:'tiled',cache:'EasyCache',output:{...defaultOptions.output!}})).toEqual(['vae','cache']);
});
test('wildcards count the switch and authored rules, never automatic seed/reroll/picks',()=>{
 expect(activeWildcards(false,{...defaultWildcard,style:'Natural Language'})).toEqual([]);
 expect(activeWildcards(true,{...defaultWildcard,seed:9,reroll:3,selection_state:{a:{enabled:true,weight:1}}})).toEqual(['enabled']);
 expect(activeWildcards(true,{...defaultWildcard,style:'Natural Language',token_budget:300})).toEqual(['enabled','style','token_budget']);
});
/** The dock badge aggregate (Workbench `postChanges`). */
const activePost=(p:Parameters<typeof postCategoryFunctions>[0])=>postCategoryOrder.flatMap(id=>postCategoryFunctions(p)[id]);
test('post counts the stages that run for the current pipeline',()=>{
 const base={video:false,audio:false,latent:false,tve:defaultTve,refine:false,sam:false,audioMode:'off'};
 expect(activePost(base)).toEqual([]);
 expect(activePost({...base,refine:true,sam:true,latent:true,tve:{...defaultTve,frameGen:true}})).toEqual(['sam','refine']);
 expect(activePost({...base,video:true,audio:true,audioMode:'clean',latent:true,tve:{...defaultTve,upscaleModel:'x.pth',denoise:true,frameGen:true},refine:true})).toEqual(['audio','latent','upscale','denoise','frameGen']);
 expect(activePost({...base,video:true,audio:false,audioMode:'off',latent:false,tve:{...defaultTve,loop:true}})).toEqual(['loop']);
 expect(activePost({...base,video:false,audio:false,audioMode:'off',latent:false,tve:{...defaultTve,loop:true}})).toEqual([]);
 expect(activePost({...base,video:true,tve:{...defaultTve,loop:true,relayVsr:true,deblur:true}})).toEqual(['deblur','loop','relayVsr']);
 expect(activePost({...base,tve:{...defaultTve,relayVsr:true}})).toEqual([]);
 expect(activePost({...base,video:true,audio:false,audioMode:'clean'})).toEqual([]);
});
test('post category function counts match nested switches and reconcile with the dock aggregate badge',()=>{
 const h3Video={
  video:true,audio:true,audioMode:'loudness',latent:true,latentSpikeGuard:true,
  h3Video:true,samVideoCuts:true,faceRefine:true,
  derope:true,deropeKeepBackground:true,deropeDistilled:true,
  tve:{...defaultTve,loop:true,upscaleModel:'x.pth',denoise:true,rtxUpscale:true},
  refine:true,refineTiled:true,sam:true,
 };
 const byCat=postCategoryFunctions(h3Video);
 expect(byCat.audio).toEqual(['audio']);
 expect(byCat.latent).toEqual(['latent','latent.spikeGuard']);
 // The bounded stream switch rides its own category now (owner decision 2026-12-15, option a): it
 // counts under `stream`, never back under `latent`.
 expect(byCat.stream).toEqual([]);
 expect(postCategoryFunctions({...h3Video,streamDecode:true}).stream).toEqual(['streamDecode']);
 expect(postCategoryFunctions({...h3Video,streamDecode:true}).latent).toEqual(['latent','latent.spikeGuard']);
 expect(byCat.regenerate).toEqual([]);
 expect(postCategoryFunctions({...h3Video,regenerate:true,regenerateTiling:true}).regenerate).toEqual(['regenerate','regenerate.tiling']);
 expect(postCategoryFunctions({...h3Video,h3Video:false,regenerate:true}).regenerate).toEqual([]);
 expect(byCat['face-analysis']).toEqual(['faceRefine','faceAnalysis.cuts']);
 expect(postCategoryFunctions({...h3Video,faceRefinePrimaryOnly:true})['face-analysis']).toEqual(['faceRefine','faceAnalysis.cuts','faceRefine.primaryOnly']);
 expect(byCat.derope).toEqual(['derope','derope.keepBackground','derope.distilled']);
 expect(byCat.model).toEqual(['upscale']);
 // Each TVE stage is its own card: RTX refine/upscale, seamless loop, RelayVSR, frame generation.
 expect(byCat['tve-rtx']).toEqual(['denoise','rtxUpscale']);
 expect(byCat['tve-loop']).toEqual(['loop']);
 expect(byCat['tve-relay']).toEqual([]);
 expect(byCat['tve-frame']).toEqual([]);
 const allTve=postCategoryFunctions({...h3Video,tve:{...defaultTve,loop:true,relayVsr:true,deblur:true,frameGen:true}});
 expect([allTve['tve-rtx'],allTve['tve-loop'],allTve['tve-relay'],allTve['tve-frame']]).toEqual([['deblur'],['loop'],['relayVsr'],['frameGen']]);
 expect(byCat.sam).toEqual([]);
 expect(byCat.refine).toEqual([]);

 const cutsWithoutFaceRefine={...h3Video,faceRefine:false,samVideoCuts:true};
 const cutsOnlyCat=postCategoryFunctions(cutsWithoutFaceRefine);
 expect(cutsOnlyCat['face-analysis']).toEqual([]);
 expect(activePost(cutsWithoutFaceRefine)).not.toContain('faceAnalysis.cuts');

 const nonH3Video={...h3Video,h3Video:false,latent:false};
 const nonH3Cat=postCategoryFunctions(nonH3Video);
 expect(nonH3Cat.latent).toEqual([]);
 expect(nonH3Cat['face-analysis']).toEqual([]);
 expect(nonH3Cat.derope).toEqual([]);

 const image={...h3Video,video:false,audio:false,refine:true,refineTiled:true,sam:true};
 const imgCat=postCategoryFunctions(image);
 expect(imgCat.refine).toEqual(['refine','refine.tiled']);
 expect(imgCat.sam).toEqual(['sam']);
 expect(imgCat.latent).toEqual([]);
 expect(imgCat.derope).toEqual([]);
 // D17: the image RTX count derives from the SAME eligibility predicate as the other image cards
 // (no duplicated `image` prop), so a non-video non-music input counts its remembered RTX stages;
 // D10: every other TVE category stays video-only, and a music pipeline carries no RTX stage at all.
 expect(imgCat['tve-rtx']).toEqual(['denoise','rtxUpscale']);
 for(const id of ['tve-loop','tve-relay','tve-frame'] as const)expect(imgCat[id]).toEqual([]);

 const h3Image=postCategoryFunctions({...image,h3Image:true});
 expect(h3Image.refine).toEqual([]);
 expect(h3Image.sam).toEqual(['sam']);
 expect(h3Image['face-analysis']).toEqual(['faceRefine']);
 expect(postCategoryFunctions({...image,h3Image:true,faceRefinePrimaryOnly:true})['face-analysis']).toEqual(['faceRefine','faceRefine.primaryOnly']);

 const music=postCategoryFunctions({...image,music:true,audio:true,audioMode:'stems'});
 expect(music.refine).toEqual([]);
 expect(music.sam).toEqual([]);
 expect(music.audio).toEqual(['audio']);
 // D10: with music set, the derived image predicate excludes the RTX stage entirely.
 expect(music['tve-rtx']).toEqual([]);
 // W5: the node-missing drop - a pack that definitively lacks the RTX refiner node sends no rtxPost on
 // the pressed image Run, so the image count excludes those stages; the video count stands (a missing
 // node lands in `unavailable` and blocks Run there), and an unknown node fact keeps counting.
 expect(postCategoryFunctions({...image,rtxNode:false})['tve-rtx']).toEqual([]);
 expect(postCategoryFunctions({...image,rtxNode:true})['tve-rtx']).toEqual(['denoise','rtxUpscale']);
 expect(postCategoryFunctions({...h3Video,rtxNode:false})['tve-rtx']).toEqual(['denoise','rtxUpscale']);
});
