# DEAS as a server

[Documentation index](README.md) · [Plan](PLAN.md)

DEAS also runs without a desktop, on another PC in the house or on a rented GPU, and shows the same interface in your browser. Models, ComfyUI and all results stay on the server.

**Which way is yours?**

| You have | Use |
| --- | --- |
| A Linux PC with an NVIDIA card, in the house | [Container on your own machine](#on-your-own-linux-machine), from other PCs through an SSH tunnel |
| A rented GPU at RunPod | [Container on RunPod](#on-runpod) |
| A server with its own domain name | [Container behind an HTTPS proxy](#on-a-server-with-a-name-of-its-own) |
| No container wanted, or an existing DEAS environment | [The program itself](#without-a-container) |

The first steps are the same everywhere: open the address, log in, install an environment under **Backend** (about 2 minutes on a fast line) and choose your model folder there.

RunPod itself and Docker Desktop are not tried yet. The program without a container also runs on Windows. The safest way in from outside is an SSH tunnel or a VPN. Whoever knows the password can install programs and use the GPU. One server belongs to one person.

## In a container

You need Docker or Podman and, for NVIDIA, the [NVIDIA Container Toolkit](https://docs.nvidia.com/datacenter/cloud-native/container-toolkit/latest/install-guide.html). There is no published image yet, so build it from the repository:

```bash
docker build -f container/Dockerfile -t deas-server .
```

ComfyUI, PyTorch and models are not in the image. DEAS installs them onto the volume; plan about 20 GB for an NVIDIA environment, plus your models.

### On your own Linux machine

```bash
docker run -d --name deas --gpus all --network host -v deas-data:/data deas-server
docker logs deas          # shows the password, only at the first start
```

Open `http://localhost:8791`. It can be reached from this machine only. With Podman write `--device nvidia.com/gpu=all` instead of `--gpus all`.

**Models you already have:** mount the folder and allow it, then choose `/models` under **Backend** when you install.

```bash
docker run -d --name deas --gpus all --network host -v deas-data:/data \
  -v /path/to/models:/models -e DEAS_FOLDERS=/models deas-server
```

The folder must belong to user 1000 inside the container and must not be writable for others; DEAS says *requires a safe owned directory* otherwise. With Docker that is the usual first user of a Linux PC. Podman without root maps users differently and needs `--userns=keep-id:uid=1000,gid=1000` in addition.

From another machine, open a tunnel and use the same address there: `ssh -L 8791:127.0.0.1:8791 you@server`.

### On RunPod

Push the image to a registry of your own and create a Pod template with it:

| Field | Value |
| --- | --- |
| Container image | your image |
| Container start command | empty |
| Expose HTTP ports | `8791` |
| Expose TCP ports | empty |
| Volume mount path | `/workspace` |
| Volume disk or network volume | 20 GB for the environment, plus your models |
| Container disk | 10 GB |
| Environment variable | `DEAS_PASSWORD` = `{{ RUNPOD_SECRET_deas_password }}`, a secret with at least 12 characters |

Open the Pod under its HTTP port 8791. DEAS finds the address by itself and keeps everything in `/workspace/deas`. Data on a volume disk is deleted with the Pod; a network volume stays.

Not tried on RunPod itself yet, only with the same settings on a local machine. If the page says `{"error":"host"}`, the log names the address the request came for: set it as `DEAS_PUBLIC_ORIGIN`.

The provider can technically read everything on a rented machine: prompts, pictures and saved keys. No password prevents that.

### On a server with a name of its own

Put a proxy that does HTTPS in front, for example [Caddy](https://caddyserver.com):

```
deas.example.com {
  reverse_proxy 127.0.0.1:8791
}
```

```bash
docker run -d --name deas --gpus all -p 127.0.0.1:8791:8791 -v deas-data:/data \
  -e DEAS_PUBLIC_ORIGIN=https://deas.example.com deas-server
```

`DEAS_PUBLIC_ORIGIN` states that an HTTPS proxy is in front. DEAS cannot check that, so do not publish the port itself (`-p 8791:8791`).

### Settings

| Variable | Meaning |
| --- | --- |
| `DEAS_PUBLIC_ORIGIN` | The exact `https://` address in the browser |
| `DEAS_PASSWORD` | At least 12 characters. Without it the first start makes one and shows it once in the log |
| `HF_TOKEN`, `CIVITAI_TOKEN`, `GITHUB_TOKEN` | API keys, all optional |
| `DEAS_FOLDERS` | More folders the browser may use, separated by colons, for example `/models`. Choose them as model folder under **Backend** |
| `DEAS_DATA` | Where everything is kept; `/data`, on RunPod `/workspace/deas` |
| `DEAS_TLS_CERT`, `DEAS_TLS_KEY` | PEM files when DEAS itself does HTTPS instead of a proxy |

Keep the password and keys out of your shell history with secrets. With Podman:

```bash
read -rs P && printf %s "$P" | podman secret create deas_password -
read -rs K && printf %s "$K" | podman secret create huggingface -
podman run -d --name deas --device nvidia.com/gpu=all --network host -v deas-data:/data \
  --secret deas_password,type=env,target=DEAS_PASSWORD --secret huggingface deas-server
```

API keys can be given as files (`--secret huggingface`, `civitai`, `github`, found in `/run/secrets`) or as the variables above (`--secret NAME,type=env,target=HF_TOKEN`); files win. On RunPod use variables such as `HF_TOKEN` = `{{ RUNPOD_SECRET_hf }}`. Keys given this way are not saved on the volume and cannot be changed in the browser. After changing a secret, create the container again.

With Podman, build with `--format docker`, or the health check in the image is left out. `podman exec deas deas-start health` asks by hand.

To update, build the new image, remove the container and start it again with the same volume. The container starts as root only to hand the volume to the user `deas` (1000); DEAS and ComfyUI never run as root.

## Without a container

Build it once ([Development](DEVELOPMENT.md#server-build-without-a-window)):

```bash
npm ci && npm run build:web
cd src-tauri && cargo build --profile local --no-default-features --features server --bin deas-server
```

```bash
deas-server --web dist-web                                  # http://127.0.0.1:8791, this machine only
deas-server --web dist-web --listen 0.0.0.0:443 --public-origin https://deas.example.com --tls-cert chain.pem --tls-key key.pem
```

`deas-server --help` lists all options. Without HTTPS it listens on this machine only; other setups do not start.

**Using the environment of the desktop app:** close the desktop app, start the server with `--environments` and the folder that *holds* the environment, and choose **Use existing environment** under **Backend**. Its model, input and output folders come with it. Only one of the two can use it at a time.

## Login

- A session ends after 12 hours without use, after 7 days, or when the server restarts. Installing, backend control and changing keys need the password again after 10 minutes.
- After five wrong passwords each further attempt waits, up to a minute. A browser that logged in before has its own count, so strangers cannot lock it out. Behind a proxy all unknown browsers share one count.
- The login page follows the language of the browser.
- With HTTPS by DEAS itself one address can hold 64 connections; a browser opens six. Behind a proxy all come from the proxy, so limit them there.
- To change the password, start the server once with a new `DEAS_PASSWORD` or `--password-file`. That also ends all sessions.

## Folders

The browser reaches only these folders, links followed:

- Input, Output, Temp and the model folders of the open environment;
- folders given with `--folder` or `DEAS_FOLDERS`. That only allows them; it does not add models by itself. They must not contain the data folder;
- `projects`, uploads and previews in the data folder. Uploads are removed after a day and at the next start.

In these folders you can also change and delete files. Programs, settings files, the login and the keys are never readable. Prompts, lyrics and notes may contain anything; other fields that begin with `/` or contain `..` are refused.

## Your keys

Hugging Face, CivitAI and GitHub keys are optional. The browser can set and delete them, but never read them; keys of a language model and the Agent API appear as `********`. They are kept in the data folder, unencrypted, readable by the server's user only. Node packs run as the same user, here as in any ComfyUI, and could read them:

- use separate keys for the server, with read access only;
- set a spending limit on keys that cost money;
- install only node packs you trust.

Language model and web search may use your own network, but not link-local addresses, where cloud hosts keep credentials.

## What is different in the browser

- File dialogs show the folders of the server and offer upload and download. "Show in folder" downloads the file.
- Settings and drafts are kept on the server, so every browser of yours shows the same. If two open windows change the same entry, the slower one asks.
- The server generates on its own machine only; pairing with another compute machine is a function of the desktop app.
- Clearing the logs asks for the password again.
- Mimic needs a DaSiWa node pack that contains its nodes; the wizard says so when the installed one is too old.
- Not available: the Comfy tab, the theme editor, app updates, the commands of the VRAM guard and own download catalogs.

## If something does not work

| What you see | Reason |
| --- | --- |
| No backend to start | There is no environment yet: install one under **Backend**, or see *Using the environment of the desktop app* |
| `{"error":"host"}` | The address in the browser is not the one in `DEAS_PUBLIC_ORIGIN` |
| `{"error":"origin"}` at login | The same, or the page was opened with `http://` instead of `https://` |
| "… can be written by other users" at the start | The data folder belongs to someone else; use a folder or volume of your own |
| *requires a safe owned directory* | The mounted folder belongs to another user; see *Models you already have* |
| Very slow previews | A debug build; use `--profile local` or the container |
