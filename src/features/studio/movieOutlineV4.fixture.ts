import type { MovieMedia } from '../../lib/movieManifest';

export const v4Cast = [
  { id: 'a', name: 'Aster', refmods: ['identity-a'] },
  { id: 'b', name: 'Beryl', refmods: ['identity-b'] },
  { id: 'c', name: 'Cedar', refmods: ['identity-c'] },
];
const places = ['aerial', 'villa', 'breakfast', 'gym', 'beach', 'pool', 'restaurant', 'cabana'];
const fixturePath = (name: string, suffix: string) => `/fixture/${name}.${suffix}`;
export const v4Media: MovieMedia[] = [
  ...v4Cast.map(person => ({ path: fixturePath(person.id, 'png'), media: 'image' as const, characterId: person.id, note: `Portrait of ${person.name}` })),
  ...v4Cast.slice(0, 2).map(person => ({ path: fixturePath(person.id, 'wav'), media: 'audio' as const, characterId: person.id, note: `Voice of ${person.name}` })),
  ...places.map(place => ({ path: fixturePath(place, 'png'), media: 'image' as const, label: 'place', note: `Setting: ${place}` })),
];
const sequence = [
  [6, 'aerial', '', '', 'The coast wakes in the morning.'],
  [9, 'villa', 'ab', 'ab', 'Aster and Beryl discover a tiny bell on an empty plate.'],
  [7, 'breakfast', 'ab', 'a', 'Aster lifts the bell while Beryl balances the plate.'],
  [8, 'gym', 'ab', 'ab', 'They practice a dramatic handoff of the bell.'],
  [7, 'beach', 'ab', 'a', 'Aster loses the sunglasses in a sandcastle.'],
  [8, 'beach', 'ab', 'b', 'Beryl picks up the sunglasses and puts them on.'],
  [7, 'pool', 'ab', 'a', 'Aster carries the empty plate through a poolside parade.'],
  [8, 'pool', 'ab', 'b', 'Beryl wears the sunglasses and raises the bell.'],
  [7, 'restaurant', 'ac', '', 'Cedar silently brings Aster the bill.'],
  [7, 'restaurant', 'ab', 'b', 'Beryl checks the bill while Aster holds the bell.'],
  [7, 'restaurant', 'ac', 'a', 'Cedar points at the plate while Aster pays the bill.'],
  [9, 'cabana', 'ab', 'b', 'Aster and Beryl make a heart with their hands under the cabana.'],
] as const;
const person = (id: string) => v4Cast.find(p => p.id === id)!;
export const v4 = sequence.map(([seconds, place, visible, voices, action], index) => {
  const activeCast = [...visible];
  const images = [...(index === 10 ? ['a'] : activeCast), place];
  return { title: `V4 scene ${index + 1}`, prompt: `V4 beat ${index + 1}. ${action}`, activeCast, seconds,
    transition: index === 11 ? 'blend' : 'cut', ...(index === 11 ? { blend: 1 } : {}),
    inputs: images.map(name => ({ media: `m${1 + v4Media.findIndex(file => file.path === fixturePath(name, 'png'))}`, role: 'reference' })),
    dialogue: [...voices].map(id => ({ characterId: id, speaker: person(id).name, language: 'French', line: `Réplique ${id} numéro ${index + 1}.` })),
    images, voices: [...voices], action,
  };
});

export function v4ForgeText(index: number, version = '') {
  const scene = v4[index];
  const projectSubject = (id: string) => `<Subject ${1 + v4Cast.findIndex(p => p.id === id)}>`;
  const definitions = scene.activeCast.map((id, i) => {
    const picture = scene.images.includes(id) ? `<Picture ${scene.images.indexOf(id) + 1}> and ` : '';
    return `${projectSubject(id)} is ${person(id).name}, with the appearance in ${picture}<RefMod ${i + 1}>.`;
  });
  definitions.push(`<Subject ${v4Cast.length + 1}> is the setting shown in <Picture ${scene.images.length}>.`);
  scene.voices.forEach((id, n) => definitions.push(`<Audio ${n + 1}> lends its timbre to ${projectSubject(id)}.`));
  const speech = scene.dialogue.map((line, n) =>
    `${projectSubject(line.characterId)} (S${n + 1}) says in their own voice: <d>[French] ${line.line}</d>`).join(' ');
  return [
    `subject_definitions:\n${definitions.join('\n')}`,
    'summary:\nA visual comedy with tight timing.',
    'retention_analysis:\nKeep the referenced character identities and setting.',
    `detailed_description:\n[Shot 1] ${scene.action} ${index === 7 ? '[Shot 2] At 00:01.375, the camera cuts closer. ' : ''}${speech} ${version} Forge chooses a low camera and a short pause.`,
    'overall_soundscape:\nNatural ambience and action sounds.',
    'non_diegetic_music:\nN/A',
  ].join('\n\n');
}
