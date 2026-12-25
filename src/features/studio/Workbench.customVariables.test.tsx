import { dock, evidence, heldJob } from './Workbench.testHarness';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { Workbench } from './Workbench';
import { I18nProvider } from '../../i18n/I18nProvider';
import { checkRecipePrerequisites } from '../../lib/recipePrerequisites';
import { scanModels } from '../../lib/models';
import { runWorkbenchJob } from '../../lib/jobs';

const runButton=()=>document.querySelector<HTMLButtonElement>('[data-run]')!;
const library={categories:{Art:[{subject:'Lighting',booru_wildcards:['soft light'],nl_wildcards:['Soft light.'],booru_presets:['cinematic'],nl_presets:['Cinematic.']}]}};

test('custom variables typed in the Wildcards tab reach the next Run without a restart',async()=>{
 localStorage.setItem('deas.pref.studio.run.wildcardEnabled','true');
 localStorage.setItem('deas.pref.studio.run.wildcard',JSON.stringify({style:'Booru',seed:7,reroll:3,token_budget:200,auto_reroll:false}));
 vi.mocked(checkRecipePrerequisites).mockResolvedValue({...evidence,allowlist:{...evidence.allowlist,checkpoints:['m.safetensors'],nodes:[...evidence.allowlist.nodes,'DaSiWa_WildcardPresetPromptBuilder']}});
 vi.mocked(invoke).mockImplementation(async command=>command==='native_wildcard_library'?JSON.stringify(library):command==='native_wildcard_packs'?[]:{entries:[],truncated:false});
 vi.mocked(scanModels).mockResolvedValue([{category:'checkpoints',name:'m.safetensors',path:'/m/checkpoints/m.safetensors',size:1,info:null}]);
 vi.mocked(runWorkbenchJob).mockResolvedValue(heldJob('variables','failed'));
 render(<I18nProvider><Workbench endpoint={evidence.baseUrl} roots={{models:'/m'}}/></I18nProvider>);
 await waitFor(()=>expect(runButton().disabled).toBe(false));
 fireEvent.change(screen.getByLabelText('Prompt'),{target:{value:'a $color cat'}});
 dock('Wildcards');
 fireEvent.change(await screen.findByLabelText(/custom/i,{selector:'textarea'}),{target:{value:JSON.stringify({color:['red','blue']})}});
 expect(localStorage.getItem('deas.pref.studio.run.customVariables')).toContain('red');
 await waitFor(()=>expect(runButton().disabled).toBe(false));
 fireEvent.click(runButton());await waitFor(()=>expect(runWorkbenchJob).toHaveBeenCalled());
 const sent=vi.mocked(runWorkbenchJob).mock.calls[0][1] as unknown as {positivePrompt:string;wildcard:{variables_json?:string}};
 expect(sent.positivePrompt).toBe('a $color cat');
 expect(JSON.parse(sent.wildcard.variables_json??'{}')).toMatchObject({color:['red','blue']});
});
