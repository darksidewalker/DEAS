import { useEffect, useId, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from 'react';
import { useI18n } from '../../i18n/I18nProvider';
import { NumberField } from '../../components/NumberField';
import type { Size } from '../../lib/resolution';
import { activeRegions, fitRegion, nextRegion, REGION_MIN, REGION_PROMPT, REGION_ROWS, REGION_SLIDER, REGION_STEP, REGION_WEIGHT, regionBetween, type RegionGate, type RegionRow } from '../../lib/regions';
import { PromptTextarea } from './PromptTextarea';
import './continuity-overlay.css';
import './regionEditor.css';

type Point={x:number;y:number};
type Gesture={pointer:number;kind:'draw'|'move'|'resize';index:number;start:Point;row?:RegionRow};
/** Pointer moves below this many pixels are a click: they select and never draw a box. */
const DRAG=4;
const percent=(v:number)=>String(+(v*100).toFixed(2));

/**
 * Region editor (docs/MASKS-AND-REGIONS.md): boxes on an empty canvas of the output size, beside a list with each region's prompt, strength
 * and position. Dragging on the canvas draws a box, dragging a box moves it, its corner resizes it; the focused box takes the arrow keys
 * (Shift resizes) and Delete. Geometry lives in fractions of the canvas (`regions.ts`). The boxes are not masks and never touch the inpaint
 * mask. `gate` = why the next job would not take them; the rows stay editable so a layout can be prepared or cleared.
 */
export function RegionEditorDialog({value,onChange,size,gate,untested,onClose,root,target}:{value:readonly RegionRow[];onChange:(rows:RegionRow[])=>void;size:Size;gate:RegionGate;/** The selected family is not one regions were measured on. */untested?:boolean;onClose:()=>void;root?:string;target?:string}){
 const {t}=useI18n(),titleId=useId(),helpId=useId();
 const dialog=useRef<HTMLDialogElement>(null),close=useRef<HTMLButtonElement>(null),canvas=useRef<HTMLDivElement>(null);
 const gesture=useRef<Gesture|null>(null),rows=useRef(value);rows.current=value;
 const [selected,setSelected]=useState(value.length?0:-1),[draft,setDraft]=useState<ReturnType<typeof regionBetween>|null>(null);
 useEffect(()=>{const el=dialog.current!;el.showModal();close.current?.focus();return()=>{if(el.open)el.close();};},[]);
 const dismiss=()=>{if(dialog.current?.open)dialog.current.close();onClose();};
 const full=value.length>=REGION_ROWS;
 const patch=(index:number,next:Partial<RegionRow>)=>onChange(rows.current.map((r,i)=>i===index?{...r,...next}:r));
 const add=(row:RegionRow)=>{onChange([...rows.current,row]);setSelected(rows.current.length);};
 const remove=(index:number)=>{onChange(rows.current.filter((_,i)=>i!==index));setSelected(s=>Math.min(s>index?s-1:s,rows.current.length-2));};
 const at=(e:ReactPointerEvent):Point=>{const r=canvas.current!.getBoundingClientRect();return {x:(e.clientX-r.left)/(r.width||1),y:(e.clientY-r.top)/(r.height||1)};};
 const grid=(v:number)=>Math.round(v/REGION_STEP)*REGION_STEP;
 const down=(e:ReactPointerEvent<HTMLDivElement>)=>{
  if(e.button!==0||gesture.current)return;
  const box=(e.target as HTMLElement).closest<HTMLElement>('[data-region-box]'),index=box?Number(box.dataset.regionBox):-1;
  if(index<0&&full)return;
  if(index>=0)setSelected(index);
  gesture.current={pointer:e.pointerId,kind:index<0?'draw':(e.target as HTMLElement).closest('[data-region-corner]')?'resize':'move',index,start:at(e),...(index>=0?{row:rows.current[index]}:{})};
  canvas.current!.setPointerCapture?.(e.pointerId);
  e.preventDefault();box?.focus();
 };
 const move=(e:ReactPointerEvent<HTMLDivElement>)=>{
  const g=gesture.current;if(!g||g.pointer!==e.pointerId)return;
  const p=at(e),r=canvas.current!.getBoundingClientRect(),dx=p.x-g.start.x,dy=p.y-g.start.y;
  if(!draft&&g.kind==='draw'&&Math.hypot(dx*r.width,dy*r.height)<DRAG)return;
  if(g.kind==='draw')setDraft(regionBetween(g.start,p));
  else if(g.kind==='move')patch(g.index,fitRegion({...g.row!,x:grid(g.row!.x+dx),y:grid(g.row!.y+dy)}));
  // The corner stops at the canvas edge; the box never moves while it is resized.
  else patch(g.index,fitRegion({...g.row!,width:Math.min(1-g.row!.x,grid(g.row!.width+dx)),height:Math.min(1-g.row!.y,grid(g.row!.height+dy))}));
 };
 const up=(e:ReactPointerEvent<HTMLDivElement>,cancel=false)=>{
  const g=gesture.current;if(!g||g.pointer!==e.pointerId)return;
  gesture.current=null;setDraft(null);
  if(canvas.current!.hasPointerCapture?.(e.pointerId))canvas.current!.releasePointerCapture(e.pointerId);
  if(cancel){if(g.row)patch(g.index,g.row);}
  else if(g.kind==='draw'&&draft)add({...nextRegion(rows.current),...draft});
 };
 const key=(e:ReactKeyboardEvent,index:number)=>{
  const row=rows.current[index],step=({ArrowLeft:[-1,0],ArrowRight:[1,0],ArrowUp:[0,-1],ArrowDown:[0,1]} as Record<string,[number,number]>)[e.key];
  if(step){
   e.preventDefault();
   const [dx,dy]=[step[0]*REGION_STEP,step[1]*REGION_STEP];
   patch(index,fitRegion(e.shiftKey?{...row,width:Math.min(1-row.x,row.width+dx),height:Math.min(1-row.y,row.height+dy)}:{...row,x:row.x+dx,y:row.y+dy}));
  }else if(e.key==='Delete'||e.key==='Backspace'){e.preventDefault();remove(index);canvas.current?.focus();}
 };
 const name=(i:number)=>t('studio.regions.region',{index:String(i+1)});
 /** One edge or size in percent of the canvas; a new edge keeps the size, a new size stays inside the canvas. */
 const edge=(row:RegionRow,i:number,field:'x'|'y'|'width'|'height')=>{
  const size=field==='width'||field==='height',limit=field==='width'?1-row.x:field==='height'?1-row.y:field==='x'?1-row.width:1-row.height;
  return <label key={field}><span>{t(`studio.regions.${field}`)} %</span><NumberField data-region-field={field} aria-label={`${name(i)}: ${t(`studio.regions.${field}`)} (%)`} min={size?REGION_MIN*100:0} max={percent(limit)} step={1} text={percent(row[field])} onCommit={n=>patch(i,fitRegion({...row,[field]:n/100}))}/></label>;
 };
 const box=(r:{x:number;y:number;width:number;height:number})=>({left:`${r.x*100}%`,top:`${r.y*100}%`,width:`${r.width*100}%`,height:`${r.height*100}%`});
 return <dialog ref={dialog} className="continuity-overlay region-editor" data-region-editor aria-labelledby={titleId} onCancel={e=>{e.preventDefault();dismiss();}}>
  <header className="continuity-overlay-header"><h2 id={titleId}>{t('studio.regions.title')} · {size.width} × {size.height}</h2><button ref={close} type="button" data-region-close onClick={dismiss}>{t('studio.close')}</button></header>
  <div className="continuity-overlay-body region-editor-body">
   {gate&&<p className="region-note region-warning" role="status" data-region-gate={gate}>{t(`studio.regions.reason.${gate}`)}</p>}
   <div className="region-layout">
    <div className="region-stage">
     <div ref={canvas} className="region-canvas" data-region-canvas role="group" aria-label={t('studio.regions.canvas',{width:String(size.width),height:String(size.height)})} aria-describedby={helpId} tabIndex={-1}
      style={{aspectRatio:`${size.width} / ${size.height}`,maxWidth:`calc(52dvh * ${size.width/size.height})`}} onPointerDown={down} onPointerMove={move} onPointerUp={e=>up(e)} onPointerCancel={e=>up(e,true)}>
      {!value.length&&!draft&&<p className="region-empty">{t('studio.regions.empty')}</p>}
      {value.map((r,i)=><div key={i} role="button" tabIndex={0} className="region-box" data-region-box={i} data-region-hue={i} data-region-on={r.on} aria-pressed={i===selected}
       aria-label={t('studio.regions.box',{index:String(i+1),prompt:r.prompt.trim()||t('studio.regions.noPrompt'),x:percent(r.x),y:percent(r.y),width:percent(r.width),height:percent(r.height)})} style={box(r)} onFocus={()=>setSelected(i)} onKeyDown={e=>key(e,i)}>
       <b aria-hidden="true">{i+1}</b><span aria-hidden="true">{r.prompt}</span><i data-region-corner aria-hidden="true"/></div>)}
      {draft&&<div className="region-box is-draft" aria-hidden="true" style={box(draft)}/>}
     </div>
     <p className="region-note" id={helpId}>{t('studio.regions.help')}</p>
    </div>
    <div className="region-list">
     <div className="region-tools"><button type="button" className="wb-dock-action" data-region-add disabled={full} title={full?t('studio.regions.full',{count:String(REGION_ROWS)}):undefined} onClick={()=>add(nextRegion(rows.current))}>{t('studio.regions.add')}</button>
      {value.length>0&&<button type="button" className="wb-dock-action" data-region-clear onClick={()=>{onChange([]);setSelected(-1);}}>{t('studio.regions.clear')}</button>}
      <output className="region-note" data-region-count>{t('studio.regions.count',{count:String(activeRegions(value).length),total:String(value.length)})}</output></div>
     {value.length>0&&<ul>{value.map((r,i)=><li key={i} className="region-row" data-region-row={i} data-region-hue={i} data-selected={i===selected} data-region-on={r.on} onFocus={()=>setSelected(i)}>
      <div className="region-tools"><label className="region-switch"><input type="checkbox" data-region-field="on" checked={r.on} onChange={e=>patch(i,{on:e.target.checked})}/><b>{name(i)}</b></label>
       <button type="button" className="wb-dock-action region-remove" data-region-remove aria-label={t('studio.regions.remove',{index:String(i+1)})} title={t('studio.regions.remove',{index:String(i+1)})} onClick={()=>remove(i)}>×</button></div>
      <PromptTextarea root={root} target={target} data-region-field="prompt" aria-label={t('studio.regions.prompt',{index:String(i+1)})} placeholder={t('studio.regions.promptHint')} rows={2} maxLength={REGION_PROMPT} value={r.prompt} onChange={e=>patch(i,{prompt:e.target.value})}/>
      {r.on&&r.weight>0&&!r.prompt.trim()&&<small className="region-warning" data-region-no-prompt>{t('studio.regions.needsPrompt',{index:String(i+1)})}</small>}
      <div className="region-tools region-strength"><span>{t('studio.regions.strength')}</span>
       <input type="range" data-region-field="slider" aria-label={t('studio.regions.strengthOf',{index:String(i+1)})} min={0} max={REGION_SLIDER} step={0.05} value={Math.min(REGION_SLIDER,r.weight)} onChange={e=>patch(i,{weight:Number(e.target.value)})}/>
       <NumberField data-region-field="weight" aria-label={t('studio.regions.strengthExact',{index:String(i+1)})} min={0} max={REGION_WEIGHT} step={0.05} text={String(r.weight)} onCommit={weight=>patch(i,{weight})}/></div>
      <div className="region-tools region-place">{(['x','y','width','height'] as const).map(f=>edge(r,i,f))}</div>
     </li>)}</ul>}
     <p className="region-note">{t('studio.regions.strengthHint')}</p>
     <p className="region-note">{t('studio.regions.background')}</p>
     {untested&&!gate&&<p className="region-note region-warning" data-region-untested>{t('studio.regions.untested')}</p>}
    </div>
   </div>
  </div>
 </dialog>;
}
