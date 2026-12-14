import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { DialCreateDialog, dialMakeGate, dialPairsCommentAsymmetry, dialPairsWire } from './DialCreateDialog';

const mocks = vi.hoisted(() => ({
  submitDialMake: vi.fn(),
  dialMakeStatus: vi.fn(),
  readDialMakeModels: vi.fn(),
}));
vi.mock('../../i18n/I18nProvider', () => ({
  useI18n: () => ({ t: (key: string, params?: Record<string, unknown>) => (params ? `${key}:${JSON.stringify(params)}` : key) }),
}));
vi.mock('../../lib/jobs', () => ({
  submitDialMake: (...args: unknown[]) => mocks.submitDialMake(...args),
  dialMakeStatus: (...args: unknown[]) => mocks.dialMakeStatus(...args),
  readDialMakeModels: (...args: unknown[]) => mocks.readDialMakeModels(...args),
}));

describe('dialMakeGate', () => {
  it('needs a model and aligned neg/pos columns', () => {
    expect(dialMakeGate('', '', '', 'a', 'b')).toBe('needModel');
    expect(dialMakeGate('m.safetensors', '', 's', '', 'b')).toBe('needPairs');
    expect(dialMakeGate('m.safetensors', '', 's', 'a', '')).toBe('needPairs');
    expect(dialMakeGate('m.safetensors', '', 's', '# comment only\n\n', 'b')).toBe('needPairs');
    expect(dialMakeGate('m.safetensors', '', 's', 'a\nb', 'x')).toBe('needPairMatch');
    expect(dialMakeGate('m.safetensors', '', 's', 'a still', 'a running')).toBe('');
    // The name law gets its own inline gate: empty computes, malformed is refused before submit.
    expect(dialMakeGate('m.safetensors', 'bad name!', '', '', 'a')).toBe('needName');
    expect(dialMakeGate('m.safetensors', 'bad.name', '', '', 'a')).toBe('needName');
    expect(dialMakeGate('m.safetensors', 'my dial', 's', 'a still', 'a running')).toBe('');
    expect(dialMakeGate('m.safetensors', 'x'.repeat(81), '', '', 'a')).toBe('needName');
    expect(dialMakeGate('m.safetensors', '', 's', 'a still', 'a running')).toBe('');
  });

  it('gates blank subjects: the door law refuses a subjects-less dial, so the dialog never starts one', () => {
    // Engine d1f2cfd: subjects is REQUIRED non-blank at the door - the gate mirrors it.
    expect(dialMakeGate('m.safetensors', 'my dial', '', 'a still', 'a running')).toBe('needSubjects');
    expect(dialMakeGate('m.safetensors', 'my dial', '   \n ', 'a still', 'a running')).toBe('needSubjects');
    // The subjects gate sits between the name law and the pair laws.
    expect(dialMakeGate('m.safetensors', '', '', '', '')).toBe('needSubjects');
    expect(dialMakeGate('m.safetensors', 'bad.name', '', '', '')).toBe('needName');
    expect(dialMakeGate('m.safetensors', 'my dial', 'a face', '', '')).toBe('needPairs');
  });
});

describe('dialPairsWire', () => {
  it('pairs the columns by line index, negative side first', () => {
    expect(dialPairsWire('a still\nb slow', 'a running\nb fast')).toBe('a still ||| a running\nb slow ||| b fast');
    expect(dialPairsWire('# skip\na still', 'a running')).toBe('a still ||| a running');
  });
});

describe('dialPairsCommentAsymmetry', () => {
  it('warns on unequal comment/blank line counts, never on equal ones', () => {
    expect(dialPairsCommentAsymmetry('a still\nb slow', 'a running\nb fast')).toBe(false);
    expect(dialPairsCommentAsymmetry('', '')).toBe(false);
    expect(dialPairsCommentAsymmetry('# note\na still', '')).toBe(true); // an EMPTY box is zero lines, not one blank
    expect(dialPairsCommentAsymmetry('# note\na still', 'a running')).toBe(true);
    expect(dialPairsCommentAsymmetry('a\n\n', 'x')).toBe(true);
    expect(dialPairsCommentAsymmetry('# c1\n# c2\na', 'x')).toBe(true);
    expect(dialPairsCommentAsymmetry('# c\na\nb', 'x\ny\n# c')).toBe(false); // one each - aligned counts
  });
});

describe('DialCreateDialog', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    // jsdom here has no showModal/close; the repo-wide pattern is a test-side polyfill.
    Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: function (this: HTMLDialogElement) { this.open = true; } });
    Object.defineProperty(HTMLDialogElement.prototype, 'close', { configurable: true, value: function (this: HTMLDialogElement) { this.open = false; } });
    mocks.readDialMakeModels.mockResolvedValue({ models: ['MiniMaxH3/h3.safetensors'] });
  });
  afterEach(() => { cleanup(); });

  it('carries only the minimal field set, subjects on top with context, and gates the run button', async () => {
    render(<DialCreateDialog endpoint="http://127.0.0.1:8188" onClose={() => {}} />);
    await waitFor(() => expect(mocks.readDialMakeModels).toHaveBeenCalled());
    // The dialog must actually be OPENED on mount - a bare <dialog> is invisible otherwise.
    expect((document.querySelector('[data-dial-create-dialog]') as HTMLDialogElement).open).toBe(true);
    // Owner ruling 2026-12-13 (the direction law): the dialog shows the wire's own order - the negative
    // column LEFT (A of `A ||| B`), the positive RIGHT - so boxes, hint and composed wire agree.
    const negEl = document.querySelector('[data-dial-make-neg]') as HTMLElement;
    const posEl = document.querySelector('[data-dial-make-pos]') as HTMLElement;
    expect(negEl.compareDocumentPosition(posEl) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // The owner minimal set: subjects, neg/pos directions, model, name - and nothing else.
    expect(document.querySelectorAll('[data-dial-make-subjects]').length).toBe(1);
    expect(document.querySelectorAll('[data-dial-make-neg]').length).toBe(1);
    expect(document.querySelectorAll('[data-dial-make-pos]').length).toBe(1);
    expect(document.querySelector('[data-dial-make-model]')).toBeTruthy();
    expect(document.querySelector('[data-dial-make-name]')).toBeTruthy();
    // Owner layout ruling: name top-left, model below it, close in the top-right corner.
    const nameEl = document.querySelector('[data-dial-make-name]')!;
    const modelEl = document.querySelector('[data-dial-make-model]')!;
    expect(nameEl.compareDocumentPosition(modelEl) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(document.querySelector('[data-dial-create-dialog] .dial-create-close')).toBeTruthy();
    expect(document.querySelector('[data-dial-make-pairs]')).toBeFalsy();
    // Subjects sit above the two direction columns in the body.
    const body = document.querySelector('[data-dial-create-dialog]')!;
    const subs = body.querySelector('[data-dial-make-subjects]')!;
    const neg = body.querySelector('[data-dial-make-neg]')!;
    expect(subs.compareDocumentPosition(neg) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const run = document.querySelector('[data-dial-make-run]') as HTMLButtonElement;
    expect(run.disabled).toBe(true); // model auto-selected but no directions yet
    fireEvent.change(neg, { target: { value: 'a still' } });
    expect((document.querySelector('[data-dial-make-run]') as HTMLButtonElement).disabled).toBe(true); // pos still empty
    fireEvent.change(document.querySelector('[data-dial-make-pos]') as HTMLTextAreaElement, { target: { value: 'a running' } });
    expect((document.querySelector('[data-dial-make-run]') as HTMLButtonElement).disabled).toBe(true); // subjects still empty - the door law
    fireEvent.change(document.querySelector('[data-dial-make-subjects]') as HTMLTextAreaElement, { target: { value: 'a face' } });
    expect((document.querySelector('[data-dial-make-run]') as HTMLButtonElement).disabled).toBe(false);
  });

  it('never starts a subjects-less create: the gate holds the run button and the hint names the door law', async () => {
    render(<DialCreateDialog endpoint="http://127.0.0.1:8188" onClose={() => {}} />);
    await waitFor(() => expect(mocks.readDialMakeModels).toHaveBeenCalled());
    await waitFor(() => expect((document.querySelector('[data-dial-make-model]') as HTMLSelectElement).value).toBe('MiniMaxH3/h3.safetensors'));
    fireEvent.change(document.querySelector('[data-dial-make-neg]') as HTMLTextAreaElement, { target: { value: 'a still' } });
    fireEvent.change(document.querySelector('[data-dial-make-pos]') as HTMLTextAreaElement, { target: { value: 'a running' } });
    const run = document.querySelector('[data-dial-make-run]') as HTMLButtonElement;
    expect(run.disabled).toBe(true);
    fireEvent.click(run); // a disabled button must never fire, and create() re-checks the gate anyway
    await act(async () => { await new Promise(resolve => setTimeout(resolve, 50)); });
    expect(mocks.submitDialMake).not.toHaveBeenCalled(); // no subjects-less dial may ride a cycle
    expect(screen.getByText('studio.dials.create.needSubjects')).toBeTruthy();
    // whitespace-only subjects gate exactly like blank ones
    fireEvent.change(document.querySelector('[data-dial-make-subjects]') as HTMLTextAreaElement, { target: { value: '  \n ' } });
    expect((document.querySelector('[data-dial-make-run]') as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText('studio.dials.create.needSubjects')).toBeTruthy();
    fireEvent.change(document.querySelector('[data-dial-make-subjects]') as HTMLTextAreaElement, { target: { value: 'a face' } });
    expect((document.querySelector('[data-dial-make-run]') as HTMLButtonElement).disabled).toBe(false);
    expect(screen.queryByText('studio.dials.create.needSubjects')).toBeNull();
  });

  it('warns when the two columns carry different numbers of commented or blank lines, without touching the wire', async () => {
    render(<DialCreateDialog endpoint="http://127.0.0.1:8188" onClose={() => {}} />);
    await waitFor(() => expect(mocks.readDialMakeModels).toHaveBeenCalled());
    expect(document.querySelector('[data-dial-pair-drift]')).toBeNull();
    fireEvent.change(document.querySelector('[data-dial-make-neg]') as HTMLTextAreaElement, { target: { value: '# note\na still\nb slow' } });
    expect(document.querySelector('[data-dial-pair-drift]')).toBeTruthy(); // 1 comment vs 0
    fireEvent.change(document.querySelector('[data-dial-make-pos]') as HTMLTextAreaElement, { target: { value: 'x\ny' } });
    expect(document.querySelector('[data-dial-pair-drift]')).toBeTruthy(); // live counts equal, gate passes, counts still differ
    fireEvent.change(document.querySelector('[data-dial-make-pos]') as HTMLTextAreaElement, { target: { value: 'x\n# note\ny' } });
    expect(document.querySelector('[data-dial-pair-drift]')).toBeNull(); // aligned counts - no warning
  });

  it('submits, polls to done and reports the saved name with the paired wire', async () => {
    mocks.submitDialMake.mockResolvedValue({ promptId: 'p1' });
    mocks.dialMakeStatus.mockResolvedValue({ state: 'done', name: 'my_dial', saved: true });
    const onSaved = vi.fn();
    render(<DialCreateDialog endpoint="http://127.0.0.1:8188" onClose={() => {}} onSaved={onSaved} />);
    await waitFor(() => expect(mocks.readDialMakeModels).toHaveBeenCalled());
    await waitFor(() => expect((document.querySelector('[data-dial-make-model]') as HTMLSelectElement).value).toBe('MiniMaxH3/h3.safetensors'));
    fireEvent.change(document.querySelector('[data-dial-make-subjects]') as HTMLTextAreaElement, { target: { value: 'a face' } });
    fireEvent.change(document.querySelector('[data-dial-make-neg]') as HTMLTextAreaElement, { target: { value: 'a still' } });
    fireEvent.change(document.querySelector('[data-dial-make-pos]') as HTMLTextAreaElement, { target: { value: 'a running' } });
    fireEvent.click(document.querySelector('[data-dial-make-run]') as HTMLButtonElement);
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith('my_dial'));
    const sent = mocks.submitDialMake.mock.calls[0][1] as { pairs: string; subjects: string };
    expect(sent.pairs).toBe('a still ||| a running');
    expect(sent.subjects).toBe('a face'); // the door law: subjects always rides a dial make now
    expect(screen.getByText(/studio.dials.create.saved/)).toBeTruthy();
  });

  it('reports a missing id with its own sentence, never the cancelled one (D16)', async () => {
    mocks.submitDialMake.mockResolvedValue({ promptId: 'p1' });
    mocks.dialMakeStatus.mockResolvedValue({ state: 'missing' });
    render(<DialCreateDialog endpoint="http://127.0.0.1:8188" onClose={() => {}} />);
    await waitFor(() => expect(mocks.readDialMakeModels).toHaveBeenCalled());
    await waitFor(() => expect((document.querySelector('[data-dial-make-model]') as HTMLSelectElement).value).toBe('MiniMaxH3/h3.safetensors'));
    fireEvent.change(document.querySelector('[data-dial-make-subjects]') as HTMLTextAreaElement, { target: { value: 'a face' } });
    fireEvent.change(document.querySelector('[data-dial-make-neg]') as HTMLTextAreaElement, { target: { value: 'a still' } });
    fireEvent.change(document.querySelector('[data-dial-make-pos]') as HTMLTextAreaElement, { target: { value: 'a running' } });
    fireEvent.click(document.querySelector('[data-dial-make-run]') as HTMLButtonElement);
    // The doc distinguishes the two terminal non-states: `missing` is an id that is not a queue row.
    await waitFor(() => expect(screen.getByText('studio.dials.create.missing')).toBeTruthy());
    expect(screen.queryByText('studio.dials.create.cancelled')).toBeNull();
  });
});
