"""Which pictures really reach the LLM: DEAS's Prompt Forge requests through the installed node pack to a recording server.

No model, GPU or running backend. The bodies are what `forgeReferences`/`forgeH3`/`writePrompt`/`findPeople`/`readCast` send
(src/lib/forge.ts) after `native_forge` staged the files; every picture is one solid colour, so the captured JPEGs prove which
picture arrived and in which order. Run with an environment that has ComfyUI's Python packages:

    <env>/venv/bin/python tools/verify_forge_vision.py --pack <ComfyUI-DaSiWa-Nodes> --comfy-root <ComfyUI>
"""
import argparse
import base64
import io
import json
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
parser.add_argument('--pack', type=Path, required=True)
parser.add_argument('--comfy-root', type=Path, required=True)
args = parser.parse_args()
pack = args.pack.resolve()
sys.path.insert(0, str(args.comfy_root.resolve()))
if not (pack / 'nodes/h3_forge.py').is_file():
    parser.error('--pack must be a ComfyUI-DaSiWa-Nodes checkout')
sys.argv = ['probe', '--cpu']
import comfy.options; comfy.options.enable_args_parsing()
import folder_paths
from PIL import Image
import importlib
import types

package = types.ModuleType('dasiwa_probe')
package.__path__ = [str(pack / 'nodes')]
sys.modules['dasiwa_probe'] = package
forge = importlib.import_module('dasiwa_probe.h3_forge')

COLOURS = {'red': (220, 20, 20), 'green': (20, 200, 20), 'blue': (20, 20, 220), 'white': (240, 240, 240)}
requests, vision = [], True


def colour(encoded):
    with Image.open(io.BytesIO(base64.b64decode(encoded))) as image:
        pixel = image.convert('RGB').getpixel((image.width // 2, image.height // 2))
    return min(COLOURS, key=lambda name: sum((a - b) ** 2 for a, b in zip(COLOURS[name], pixel)))


class Recorder(BaseHTTPRequestHandler):
    """Just enough Ollama: capabilities, chat, unload."""
    def do_GET(self):
        self.reply({'models': []})

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        if self.path == '/api/show':
            return self.reply({'capabilities': ['completion'] + (['vision'] if vision else [])})
        if self.path == '/api/chat':
            requests.append([[colour(i) for i in m.get('images', [])] for m in body['messages'] if m['role'] == 'user'][-1])
        self.reply({'message': {'role': 'assistant', 'content': 'x'}, 'response': '', 'done': True, 'done_reason': 'stop'})

    def reply(self, value):
        data = json.dumps(value).encode()
        self.send_response(200); self.send_header('Content-Length', str(len(data))); self.end_headers(); self.wfile.write(data)

    def log_message(self, *_):
        pass


failures = 0


def check(name, call, body, expected):
    """The answer 'x' is no usable draft, so the pack may refuse it afterwards; what was sent is the subject here."""
    global failures
    requests.clear()
    try:
        call({'model': 'ollama:probe', 'settings': settings, **body})
        end = 'answered'
    except forge.ForgeError as error:
        end = error.code
    seen = requests[0] if requests else None
    good = seen == expected
    failures += not good
    print(f"{'ok  ' if good else 'FAIL'} {name}: sent {seen}, expected {expected} ({end})")


server = HTTPServer(('127.0.0.1', 0), Recorder)
threading.Thread(target=server.serve_forever, daemon=True).start()
settings = {'ollama_url': f'http://127.0.0.1:{server.server_port}'}
with tempfile.TemporaryDirectory() as folder:
    folder_paths.set_input_directory(folder)
    for name, value in COLOURS.items():
        Image.new('RGB', (64, 64), value).save(Path(folder) / f'{name}.png')
    h3 = lambda body: forge.generate(body, folder)
    picture = lambda name, **more: {'kind': 'image', 'path': f'{name}.png', **more}
    run = {'brief': 'a walk', 'duration': 5, 'shots': 'Auto', 'detail': 5, 'creativity': 'balanced', 'easy': False, 'see_pictures': False}
    frame = {'role': 'keyframe', 'subject_group': ''}
    labelled = [picture('red', role='subject', subject_group='A', easy_role='character-1'), picture('blue', role='subject', subject_group='', easy_role='place')]
    check('first and last frame, automatic', h3, {**run, 'mode': 'FL2VA', 'references': [picture('red', **frame), picture('blue', **frame)]}, ['red', 'blue'])
    check('labelled pictures, switch off', h3, {**run, 'mode': 'REF2VA', 'easy': True, 'references': labelled}, [])
    check('labelled pictures, switch on', h3, {**run, 'mode': 'REF2VA', 'easy': True, 'see_pictures': True, 'references': labelled}, ['red', 'blue'])
    mixed = [picture('green', role='subject', subject_group='A', easy_role='character-1'), {'kind': 'video', 'role': 'motion', 'stream': 'both', 'duration_seconds': 3}, {'kind': 'audio', 'duration_seconds': 3}]
    check('mixed references: pictures only, no video frame', h3, {**run, 'mode': 'REF2VA', 'references': mixed}, ['green'])
    check('prompt writer (a sampled video frame travels the same way)', lambda body: forge.write(body, folder), {'write_for': 'LTX 2.3', 'idea': 'a walk', 'detail': 5, 'creativity': 5, 'images': ['blue.png', 'red.png']}, ['blue', 'red'])
    check('Find people', lambda body: forge.find_people(body, folder), {'path': 'white.png', 'request_id': '0'}, ['white'])
    check('Read a Cast card', lambda body: forge.read_cast(body, folder), {**run, 'mode': 'REF2VA', 'easy': True, 'references': labelled, 'character': 1, 'shot_briefs': []}, ['red'])
    vision = False
    check('model without vision writes blind', h3, {**run, 'mode': 'I2VA', 'references': [picture('red', **frame)]}, [])
server.shutdown()
sys.exit(1 if failures else 0)
