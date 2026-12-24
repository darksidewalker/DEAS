"""Split an all-in-one YuE2 checkpoint into the diffusion / text encoder / VAE files ComfyUI's separate loaders read, and prove
on the CPU that both forms run the same song: the graphs DEAS compiles go through the real core nodes, no server, no GPU.

  <comfy python> -I tools/verify_split_yue2.py <checkpoint> <scratch folder> --comfy-root <checkout> [--graphs <dump.json>]

The scratch folder gets `diffusion_models/`, `text_encoders/` and `vae/` (byte copies of the tensors).
The diffusion file keeps its `model.diffusion_model.` prefix: core's UNETLoader guesses the prefix by counting keys, strips `model.` from a
prefix-free YuE2 file, keeps only `layers.*` and then cannot recognize it (measured on 4bfeebcfa). `--graphs` takes the
`dump_yue2_graphs` test output and runs its `aio` and `split` graphs; without it only the split and the header listing run."""
import argparse
import hashlib
import json
import os
import struct
import sys
from pathlib import Path

# folder: (prefix in the checkpoint, prefix in the separate file)
PARTS = {'diffusion_models': ('model.diffusion_model.', 'model.diffusion_model.'), 'text_encoders': ('text_encoders.', ''), 'vae': ('vae.', '')}


def header(path):
    with open(path, 'rb') as file:
        size = struct.unpack('<Q', file.read(8))[0]
        return json.loads(file.read(size)), 8 + size


def split(checkpoint, out):
    """Copy each component's tensors unchanged into its own file; existing files are kept."""
    tensors, start = header(checkpoint)
    metadata = {k: v for k, v in tensors.pop('__metadata__', {}).items() if isinstance(v, str)}
    files = {}
    for folder, (prefix, kept) in PARTS.items():
        target = out / folder / f'{checkpoint.stem}_{folder}.safetensors'
        files[folder] = target
        if target.exists():
            continue
        chosen = sorted(((k, v) for k, v in tensors.items() if k.startswith(prefix)), key=lambda e: e[1]['data_offsets'][0])
        if not chosen:
            raise SystemExit(f'{checkpoint.name} holds no {prefix}* tensors: not an all-in-one checkpoint')
        head, end = {'__metadata__': metadata}, 0
        for key, tensor in chosen:
            size = tensor['data_offsets'][1] - tensor['data_offsets'][0]
            head[kept + key[len(prefix):]] = {**tensor, 'data_offsets': [end, end + size]}
            end += size
        text = json.dumps(head).encode()
        text += b' ' * (-len(text) % 8)
        target.parent.mkdir(parents=True, exist_ok=True)
        partial = target.with_suffix('.partial')
        with open(checkpoint, 'rb') as source, open(partial, 'wb') as file:
            file.write(struct.pack('<Q', len(text)) + text)
            for _, tensor in chosen:
                first, last = tensor['data_offsets']
                source.seek(start + first)
                while first < last:
                    block = source.read(min(last - first, 1 << 24))
                    file.write(block)
                    first += len(block)
        partial.rename(target)
    return files


def run(graph, nodes):
    """Execute a small API graph in dependency order and return the saver's audio input."""
    done = {}

    def value(node):
        if node not in done:
            entry = graph[node]
            inputs = {k: value(v[0])[v[1]] if isinstance(v, list) else v for k, v in entry['inputs'].items()}
            cls = nodes.NODE_CLASS_MAPPINGS[entry['class_type']]
            if hasattr(cls, 'execute') and hasattr(cls, 'define_schema'):
                cls = cls.PREPARE_CLASS_CLONE(None) if hasattr(cls, 'PREPARE_CLASS_CLONE') else cls
                done[node] = tuple(cls.execute(**inputs).result)
            else:
                done[node] = getattr(cls(), cls.FUNCTION)(**inputs)
            print('ran', node, entry['class_type'], flush=True)
        return done[node]
    link = graph['7']['inputs']['audio']
    return value(link[0])[link[1]]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('checkpoint', type=Path)
    parser.add_argument('scratch', type=Path)
    parser.add_argument('--comfy-root', type=Path, required=True)
    parser.add_argument('--graphs', type=Path)
    args = parser.parse_args()
    checkpoint, scratch, root = args.checkpoint.resolve(), args.scratch.resolve(), args.comfy_root.resolve()
    graphs = json.loads(args.graphs.read_text(encoding='utf-8')) if args.graphs else None
    files = split(checkpoint, scratch)
    for folder, path in files.items():
        print(folder, path.name, len(header(path)[0]) - 1, 'tensors')
    if not graphs:
        return
    os.environ['CUDA_VISIBLE_DEVICES'] = ''
    sys.argv = ['probe', '--cpu']
    os.chdir(root)
    sys.path.insert(0, str(root))
    import comfy.options
    comfy.options.enable_args_parsing()
    import asyncio
    import folder_paths
    import torch
    folder_paths.add_model_folder_path('checkpoints', str(checkpoint.parent), is_default=True)
    for folder in PARTS:
        folder_paths.add_model_folder_path(folder, str(scratch / folder), is_default=True)
    import nodes
    asyncio.run(nodes.init_extra_nodes(init_custom_nodes=False))
    names = {'yue2.safetensors': checkpoint.name, 'yue2_diffusion.safetensors': files['diffusion_models'].name,
             'yue2_text_encoder.safetensors': files['text_encoders'].name, 'yue2_vae.safetensors': files['vae'].name}
    sums = {}
    with torch.inference_mode():
        for form in ('aio', 'split'):
            graph = graphs[form]
            for node in graph.values():
                node['inputs'] = {k: names.get(v, v) if isinstance(v, str) else v for k, v in node['inputs'].items()}
            audio = run(graph, nodes)
            wave = audio['waveform'].float().cpu().contiguous()
            assert torch.isfinite(wave).all() and wave.abs().max() > 0, f'{form}: silent or invalid audio'
            sums[form] = hashlib.sha256(wave.numpy().tobytes()).hexdigest()
            print(form, tuple(wave.shape), audio['sample_rate'], f'peak {wave.abs().max():.3f}', sums[form][:16], flush=True)
    assert len(set(sums.values())) == 1, 'the split files and the all-in-one checkpoint made different audio'
    print('IDENTICAL')


if __name__ == '__main__':
    main()
