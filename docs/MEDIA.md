# Media browser, previews and metadata

[Documentation index](README.md) · [Plan](PLAN.md)

## Purpose and prerequisites

The Media dock browses configured Input/Output folders and previews local image/video/audio assets. Open a checked DEAS environment; folder access is native and separate from resource downloads. The library is a filesystem browser, not a durable project/collection database.

## Browse and select

**Output · Starred · Input** are direct navigation buttons: Output opens `raw/`, Starred opens `starred/`, Input opens the configured input folder and has no per-tile stars. There is no light switch. The active button follows the successfully opened folder. This changes browsing only, preserving search/type/sort/depth and editor state; it does not move media or start work. If the fixed `raw/` or `starred/` directory is missing, opening it initializes that direct child beneath the native-approved selected Output root. The root itself and arbitrary missing browse paths are not created; unsafe roots, occupied file names and permission failures remain visible errors. Existing media stays untouched.

The left folder navigator starts at the configured Output folder, displayed as **root**, with `raw/`, `starred/` and their relative subfolders beneath it. It does not show filesystem ancestors such as `/data/…`; parent navigation stops at the anchor. Input outside Output has its own Input anchor, and explicitly picked external folders start at that selected folder. Clicking/expanding folder names, Output/Starred/Input shortcuts, depth (1–5, default 3), search and sorting help locate media. Native operations still use validated full paths internally. The drag/drop guidance is plain inline text immediately after Depth, not an overlay on the file view; it wraps with the header on narrow windows. Depth uses a compact selector, and the sort/type/view dropdowns share the search field's height. Tiles contain files rather than folders. Symlink/hidden-tree descent remains restricted. Search/sort and the **View** picker (Tiles, Large thumbnails, List) in the dock also serve Models/LoRAs without changing their stored selections.

**Scrub video tiles** (beside the view picker, off by default) lets a video tile follow the mouse: hover it and the picture moves from the start (left edge) to the end (right edge) through ten cached frames, without playing the video. The frames are made once per file and cached. Images use native cached thumbnails where available; animated WebP/GIF tiles show a still frame to avoid persistent decoder/repaint work. Audio tiles show a small waveform from the native peak decoder, cached on disk per file (path, size and modification time), so a file is decoded once; files without an audio track, or whose peaks cannot be read, keep the ♪ glyph. Only visible tile rows plus spare rows render. Selecting a file loads its preview and bounded embedded metadata; OS-dropped files can also be inspected. Right-click a file for **Open in folder**: the system file manager opens the folder that contains it (on Windows and macOS with the file selected). Source files are not rewritten by browsing.

## Starred generated media

The star beside a tile, central preview, full-window viewer or queue result physically moves that file into **Output → starred**, using the configured DEAS/ComfyUI output folder (otherwise the checked environment's `ComfyUI/output`). Existing output files also work after restart; a retained job/completion record is not required. Native preparation, running/queued or uncertain jobs block moves. Input and external files are not silently moved.

Normal DEAS generations go to **Output/raw/<Output naming>**. Starring switches the base to **Output/starred/<Output naming>**; Unstar switches it back to **Output/raw/<Output naming>**, keeping every named subfolder and the current filename. Example: `Output/raw/image/2026-10-19/result.png` ↔ `Output/starred/image/2026-10-19/result.png`. The filled star performs Unstar; no database, receipt or retained job history is required, so existing starred files work too. Moves safely create missing target subdirectories. Browsing may initialize only the two fixed direct Output children `raw/` and `starred/`; it does not create arbitrary naming subfolders. Star collisions add a numeric suffix without overwriting; Unstar refuses an occupied target and preserves the starred file. A collision suffix stays part of the filename. Existing older outputs outside `raw/` may still be starred, then unstar into `raw/` under the same relative named path. No existing files are migrated automatically.

Availability checks inspect filesystem metadata only; they do not decode every image just to draw a star. The actual move checks open-file identity and observes size/mtime stability once before the no-clobber rename. The bytes are not rewritten or validated as playable content; the observation cannot exclude a future external writer. Retained native output aliases are repaired only when their captured backend-launch output-root identity matches the moved file's root. Changing saved folders does not retroactively change a running backend's launch directory.

The fixed `raw/` and `starred/` bases always belong to the currently selected Output root. Switching Output does not authorize moves from the previous root. The earlier receipt-only proposal has been removed: no `.deas-stars/` metadata is read or created, and no media is copied to a second archive.

Native validation determines whether the action is available. Project-managed files and files with detected JSON/TXT/XMP sidecars are explicitly blocked until reference-aware/grouped moves exist; do not move those files manually to work around the restriction. Missing, read-only or unsafe files also show an unavailable reason. Successful moves refresh the browser and update retained output/preview references without changing submitted generation settings. Recent-generation history also repairs current output locations, including records loaded after restart, while preserving executed intent. Optional history-write failure is reported separately: the successful physical move is not repeated or undone. This does not add durable project recovery; see [Studio history](STUDIO.md#recent-generation-history). Directory and media identities are checked again before and after the rename. An interrupted namespace change attempts no-clobber rollback; if restoration cannot be confirmed, inspect the reported source/destination directories before retrying. Failed moves do not repair aliases to an unverified destination. Failures reach shared Logs; do not assume a clicked star succeeded or that a concurrently renamed source path was restored.

## Paired image post-processing products

For image Runs with the optional refine chain, the queue labels **Original** (complete pre-refine composition) and **Processed** (final result) from the submitted graph, not filename guesses. The `_original` baseline and existing final-prefix files are ordinary output files, discoverable under Output; no separate media database is introduced. Select each result for its existing actions, or use Slider with a checked local job output root to compare the pair. Already-reported completed products remain usable on failed/cancelled jobs; the job is not marked successful. PNG-only native preview/Save As and the existing local WebP path retain their format limits. Baseline-before-failure ordering remains unguaranteed; see [Post-Processing](STUDIO.md#post-processing). Star/unstar preserves role metadata on in-session job references and keeps all normal move restrictions.

## Working with media

**Export without metadata…** opens Save As. Choosing an occupied filename, including
the source itself, requires a separate replacement confirmation. Cancel keeps all
files intact. DEAS prepares the clean file before replacing the captured destination;
if that destination changes meanwhile, it refuses replacement or reports a recovery
file instead of overwriting a new arrival. See [Studio](STUDIO.md) for format limits.
Replacement is not a crash-recovery transaction: a process or power failure between
capturing the old destination and publishing the clean file can leave the old file
in the same folder as `.deas-replaced-*`, with its original metadata still present.
Show hidden files and inspect that recovery file before retrying or deleting it;
startup does not restore it automatically.

Use [Studio](STUDIO.md) for image-to-image, masks, inserts, last-frame marking and output comparison. Image edits consume approved backend-resolvable input/output references; unsupported origins/formats show a blocker. Up to four visible inserts/masks and ephemeral source-owned drafts are not a persistent media project. Metadata **Use these settings** restores supported values explicitly; **Open in Comfy** imports a stored editor workflow without queueing it.

## Playback and limits

Audio files preview as a music player: a waveform from the native peak decoder whose played part fills from the left while the bars stay put, click anywhere in the waveform to seek, and the usual play/seek/volume controls (Library → Media, Movie Maker and every other preview that shows audio). Without peaks, or in the browser, the plain controls remain.

On Linux, Workbench video (browsed, source, reference and output) plays through the embedded native libmpv player; reference thumbnails come from a bounded cached FFmpeg frame. Audio (including FLAC music results) still uses WebKit `<audio>` with the bundled GStreamer plugins. Windows and browser builds use the media element. The earlier WebKit/GStreamer Matroska crash no longer applies to Linux video; full native playback acceptance (audible A/V sync, resources, Windows) is still open. See [video limitations](STUDIO.md#video-generation) and [verification](VERIFICATION.md). Originals must remain intact.

Collections/tags, persistent asset revisions and general montage remain [planned integrations](PLAN.md#49-reference-project-ports).

## Errors

Retry a failed child listing locally; do not clear unrelated folders or run as root. Check selected folder permissions and Backend status. A file extension/thumbnail does not establish codec support. Use [Logs](LOGS.md) for diagnostics and report OS/GPU/version plus the error without private paths/tokens where possible.

## Compare two videos

**Compare videos…** plays two local videos on one clock, for example a clip before and after an upscale, or two seeds. Files are only read.

Open it from

- **Library → Media**: pick two videos and press **Compare the two**, use **Compare videos…** in the toolbar, or right-click a video.
- **Studio**: **More → Compare videos…** on a video result or a video in the Media dock. A result with *Original* and *Processed* files opens both; a result made from a video (for example Video to Video) opens beside its source while DEAS still knows it.

In the window, choose A and B from the list of videos in the same folder or with **Browse…** (two files fill both sides).

| View | Shows |
| --- | --- |
| **Side by side** | A on the left, B on the right |
| **Wipe** | One picture, A left of the divider and B right of it. Drag on the picture or use the slider |
| **Blend** | Both on top of each other; the slider sets the mix |
| **Difference** | Black where both are the same. **Brighten** (up to ×16) makes small differences visible |

The mouse wheel zooms both videos at the pointer, the middle button moves the zoomed picture and **Fit** shows all of it again. Space plays and pauses; `,` `.` and Shift+←/→ go one frame back or forward. **Sound** plays A, B or nothing; a video without sound cannot be chosen there. **Repeat** starts over at the end (off by default).

Videos that do not match can still be compared, and a line under the picture says what differs:

- *Size:* the smaller picture is fitted whole into the shape of the larger one, never cropped or stretched.
- *Frame rate:* every frame appears at its own time; single steps follow the faster video.
- *Length:* the shorter video stays on its last frame while the other one plays on.

On Linux one embedded libmpv player decodes both files, so they cannot drift apart; it needs `libmpv` and FFmpeg's `ffprobe`. On Windows and in the browser two web players are kept together (corrected when they are more than 60 ms apart) and the codec support is the web view's. The picture is compared in 8 bit, and on Linux at most 4096 px per side: this is not a bit-exact or HDR analysis. Each file may be up to one hour long.

## Assemble videos into one file

**Assemble videos…** puts 2 to 16 videos beside each other in one new MP4, for example a comparison to post. Open it like *Compare videos*: pick the videos in **Library → Media** and press **Assemble**, use the toolbar or right-click menu, or **More** in Studio. To join clips one after the other use [TVE's processing queue and Finish](STUDIO.md#tve-workspace) instead.

1. Order the videos with ↑ and ↓. The order is left to right, then the next row; an incomplete last row is centred.
2. Choose the layout (side by side, on top of each other, or a grid with a number of columns) and what happens to videos of another shape: whole picture with bars, fill and crop, or stretch. **Tile shape** follows the first video unless you choose one.
3. **Largest side** limits the finished picture. Tiles are as large as the largest video needs, so a small clip beside its upscale does not cost the upscale any detail.
4. **Length**: the longest video (shorter ones hold their last frame) or the shortest.
5. **Labels** (off by default) are drawn into the picture at the chosen place and size. They start as the file names and can be edited.
6. **Sound**: none, one video, or a mix of all videos that have sound. Videos without sound are left out of the mix.
7. **Preview frame** renders one real frame from the middle of the film. **Export…** asks for a file name and works in the background with progress and **Stop**; you can close the window and open it again meanwhile. An existing file is never replaced (`name-2.mp4` is made instead), and Stop leaves nothing behind.

The file is AV1, 8 bit, BT.709, with AAC sound at the frame rate of the fastest video, without metadata. **Encoder: Automatic** uses an NVIDIA card that can encode AV1 and otherwise SVT-AV1 on the processor; **Processor only** leaves the graphics card free. DEAS needs FFmpeg with one of these encoders ([Backend → Components](BACKEND.md) can install FFmpeg on Windows). Labels need a system font; Chinese, Japanese and Korean labels need Noto Sans CJK on Linux.

| Message | What to do |
| --- | --- |
| *This file cannot be read as a video clip* | Remove it, or convert it to MP4, MOV, MKV or WebM |
| *Labels are not possible here* | Install a font (DejaVu, Noto or Liberation) or switch **Labels** off |
| *This FFmpeg has no AV1 encoder…* | Install an FFmpeg build with SVT-AV1 |

## Send to TVE

Right-click a local video (Studio Media dock or **Library → Media**), or use **More → Send to
TVE** in the Studio preview, to open **Studio → TVE** with that video as the source. TVE
inspects it exactly like a picked tile and shows **Received from Media: <name>**; nothing is
uploaded or enhanced until you choose stages and start an enhancement. Sending another video
while an inspection is still running waits for it, then inspects the new one; a file deleted
meanwhile is skipped. Not offered for pictures, audio, browser drops without a local path,
or in Beginner (which has no TVE tab).

**Send to TVE Finish** (tile menu, and **Send to TVE Finish (n)** for picked files in Library →
Media) adds the videos to **Studio → TVE**'s processing queue (several at once as one merge group) for a trimmed, joined,
optionally watermarked release export without metadata; see
[Studio → TVE workspace](STUDIO.md#tve-workspace). Nothing is exported until you choose **Export…**.

## Folders and moving files

Organize generated media in your own folders **inside Output → raw** and **Output → starred**
(any depth). Folders are real folders on disk; DEAS keeps no separate album list.

- **New folder…** (header button, while a raw/starred folder is open, or right-click a
  folder in the tree) creates a folder there. Names must be visible (no leading dot, no
  trailing dot or space) and may not contain `/ \ : * ? " < > |`; existing names are refused.
- **Move to… (n)** in **Select files** moves the selected Output files into a chosen folder,
  optionally into a new subfolder created first. You can also drag a tile onto a folder in
  the tree; the folder under the pointer highlights as the drop target and a small card
  (thumbnail and name) follows the cursor instead of the whole tile. Dragging one of several
  selected tiles moves the whole selection.
- **Rename folder…** (right-click a folder) renames it. If a folder with the new name already
  exists, the two are merged. Output → raw and Output → starred themselves cannot be renamed.

Every file is moved on its own with the same checks as the star: nothing is overwritten
(a clash adds `-1`, `-2`, …), generation must be idle, files with JSON/TXT/XMP sidecars and
project-managed files stay put, and queue, history, star and selection references follow the
file. A rename therefore moves the media files one by one (up to 1000 entries per folder) and
removes the old folder only once it is empty; non-media files or files that could not be moved
keep it, and the result lists them. Moving a file into **starred/…** stars it; unstarring keeps
its folder path (`starred/People/a.png` → `raw/People/a.png`). Renaming a folder under raw does
not rename the same-named folder under starred. Input and external folders are not moved
(drafts reference Input files by name); copy into Input with the intake field instead.

## Bulk actions

**Select files** turns tiles into checkboxes (up to 500 per batch; changing folder,
type, search or depth clears the selection). Besides **Delete selected…**:

- **Star (n)** moves every selected Output file that is not starred into
  **Output → starred**, keeping its subfolders, exactly like the per-file star.
  **Unstar (n)** moves selected starred files back into **Output → raw**. Files are
  moved one after another with the per-file checks; the listing refreshes once at
  the end. Files that could not be moved (for example while a generation runs, or
  because of sidecar files) stay selected and are listed with their reason.
- **Export without metadata (n)…** asks for a folder once, then writes a copy of every
  selected Output file without prompt, workflow or settings, named
  `<name>-clean.<ext>` (`-clean-2`, `-clean-3`, … when that name exists). Existing
  files are never replaced and the sources stay untouched. Input and external files
  are skipped by the count; per-file failures are reported after the batch.

The same buttons appear in the Studio Media dock and in **Library → Media**. Library → Media
adds **Rate & tag… (n)** (see [Ratings, tags, notes and search](#ratings-tags-notes-and-search)).

## Ratings, tags, notes and search

Library → Media keeps a **media index**: a rating (1–5 stars), tags and notes per file,
plus a cache of what each file's embedded metadata says (prompt, model, LoRAs, seed,
sampler, model family, picture size, duration). The star (favourite folder) and the
rating are separate: starring moves the file into **starred/**, rating only records stars.
The sort list gains **Top rated** (desktop app): most stars first, unrated files last, newest
first within the same rating.

- **Details pane:** pick a file; click a star to rate it (click the same star again to
  clear the rating), type tags separated by commas and choose **Add**, remove a tag with
  its **×**, write notes and choose **Save notes**. Every change is saved at once; nothing
  is written while you only browse. This works for any file you can open, including
  external folders.
- **Rate & tag… (n):** with files picked, set or clear the rating and add or remove tags
  on all of them in one step; fields you leave alone stay as they are on each file.
- **Search:** the search field of Library → Media searches the file name, prompt, model,
  LoRAs, tags and notes of the current folder **and its subfolders** (words match from
  their start, all words must match). Results replace the folder's files; clear the field
  to browse the folder again. Searching reads new and changed files of that folder into
  the index first (unchanged files are skipped, so later searches start at once).
- **Search & filter** (toolbar, off by default; the bar also appears while the search field
  holds text) shows the filter bar for the current folder and below: **Model**, **LoRA**, **Family**, **Rating**, **Month**, **Tag** and
  **Review** (kept / not reviewed, see [Review and player](#review-and-player)), each with
  the number of matching files. A filter's own counts ignore that filter, so you can
  switch between values without clearing first. **Clear filters** resets them.
  **Rescan** reads new and changed files again; **Rebuild index** forgets the cached
  metadata and reads Output, Input and the current folder from scratch (ratings, tags
  and notes are kept). Up to 5,000 newest results are shown; the bar says when more match.

Files keep their rating, tags and notes when DEAS moves them (star, unstar, **Move to…**,
folder rename) and when you move or rename them outside DEAS: the next scan of the new
folder recognises the file by its content (size plus the first and last 64 KiB), as long
as exactly one file matches. Files moved to the trash keep their data for a restore, and a new file that gets the same name starts without it;
deleting permanently removes it.

**Backups:** every change writes `media-index-backups/latest.json` in the DEAS data folder
(Linux `~/.local/share/com.dasiwa.deas/`, Windows `%APPDATA%\com.dasiwa.deas\`), plus one
dated copy per day (the last seven are kept). **Restore backup…** in the filter bar
replaces all ratings, tags and notes with a backup you pick; the current state is saved
as `before-restore-<time>.json` first, so a restore can be undone the same way. On
Windows, `before-path-repair-<time>.json` is the state before DEAS merged entries that
older versions had saved twice for one file. Entries
whose files are missing are kept and come back when the file reappears.

The index lives in `media-index.sqlite3` in the DEAS data folder. The metadata summary is
for search only; **Use these settings** and the metadata list read the file itself.

## Review and player

**Review** (Library → Media toolbar) opens the files shown right now — the folder, or the
search/filter results — full-window, starting at the selected file; **Review selected (n)**
in the selection bar opens only the picked files. Pictures zoom like the preview viewer;
videos play through the native player in the Linux app. Keys:

| Key | Action |
|---|---|
| **Enter** | Keep: marks the file as kept (the **Review** filter shows Kept / Not reviewed) and moves to the next file |
| **Delete** | Moves the file to the system trash (Input/Output files only). It never deletes permanently: on a drive without a trash nothing happens and a note says so |
| **F** | Star or unstar (Output files) |
| **1**–**5**, **0** | Rate, or clear the rating |
| **Z** (or Ctrl+Z) | Undo the last keep, rating, star or trash of this review, back to 50 steps. Trash is undone by restoring the file from the trash (Linux; on Windows restore from the Recycle Bin; Undo then goes on with the files before it) |
| **←** / **→** | Previous / next file |
| **I**, **L**, **M**, **V** | Info, Loop, Sound, Videos only |
| **,** / **.**, **Shift+←** / **Shift+→** | One frame back / forward in a video (pauses) |
| **Esc** | Close; the details pane then shows the last reviewed file |

Nothing is changed before you press a key or click. The toolbar shows the file's stars and
whether it is kept, and holds **Keep**, **Trash** and **Undo** buttons for the same actions.
**Loop** repeats the current video, **Play through** moves on to the next file when a video ends (no effect while Loop is on), **Sound** plays video sound (off = muted), **Videos only**
skips pictures and audio, and **Info** shows rating, tags, notes and the embedded metadata
beside the file; typing there never triggers the review keys. All five are off by default
and remembered.

**Privacy blur** (Library → Media toolbar, off by default) blurs picture thumbnails in every
media browser, and the picture in the details pane, until you point at them. The full-window
viewer and the native video player are never blurred.

## Posted on (release records) and provenance

The details pane's **Posted on** section records where a file was posted: platform (Civitai is
suggested; any name up to 40 characters works), the post link, the date and a note, with
**Record post**. One record per platform; recording the same platform again replaces it, and ×
removes it. DEAS uploads nothing and opens no web page: this is your own record. Tiles of posted
files carry a ✓ badge with the platforms, and the filter bar gains **Posted** (per platform, or
*Not posted*). In the selection bar's rating/tag dialog, **Mark posted** records a platform and
date for every picked file at once (an existing record for that platform is replaced, its link
and note cleared).
After a **Studio → TVE → Finish** export, **Record release** on the finished job opens this
section for the new file in Library → Media; nothing is recorded until you save it.

**Made from** / **Used in** link exports to their sources: a TVE Finish export (one clip or a
join) and a Movie Maker film record the clips they were made from; a frame sent from a video
(Analysis frame picker, **Use frame N**, Dark Wizards, Prompt Forge video references) records its
video, every cell of a Grid wizard export records the output it was copied from, and a TVE
enhance result records the source video it was enhanced from. Click a name to show that
file. Like ratings, records follow files you move (in DEAS or outside, by content fingerprint),
are part of the index backup and are restored with it.

## Edited metadata

The details pane's **Edited metadata** section lets you correct or add a file's prompt, model,
family, seed or sampler in the index, mainly for files DEAS did not make (for example a Suno
track in Input, which carries no generation metadata). Pick the **Field**, type the **Value**
(up to 8 KiB; surrounding spaces are trimmed) and **Save**; choosing a field that already has an
edited value fills it in for changing. Each edited value is listed with an *edited* marker and ×
removes it, bringing the file's own value back.

Edited values win over the file's own in the index: the search box finds the edited prompt and
model (not the file's own any more), and the **Model** and **Family** filters and their counts
use the edited model and family. The file itself is never rewritten, and the **Metadata** panel
below keeps showing what is embedded in the file. Edits are user data like ratings: **Rebuild**
keeps them, they follow moved files, and they are part of the index backup and its restore
(index schema 4; older indexes gain the table on first open).

## Copy prompt and parameters

The metadata list (Library → Media details, Studio's Metadata dock, Review's Info) has
**Copy prompt**, **Copy negative prompt** and **Copy parameters**. **Copy parameters** copies
the file's own A1111 text (the `parameters` text DEAS's saver writes, which Civitai reads when
you upload) exactly as stored. When a file or a queue entry has none, it rebuilds that text from
the settings it does have — prompt, LoRAs as `<lora:name:weight>`, Steps, Sampler, Schedule
type, CFG scale, Seed, Size, Model — and the status says it was rebuilt. **Copy prompt** is also
in a picture's or video's right-click menu and the preview's **More**.

## Frame by frame

The video in the Library → Media details pane, in Review and the full-window viewer, in Studio's
preview (finished videos and browsed files), the Slider compare, Studio references, TVE → Finish and
Dark Wizards' Movie Maker has two frame buttons left of the timeline, **◀|** one frame back and **|▶** one
frame forward, and shows the current frame number. Each step pauses the video. Keys, while the
player is on screen:

| Key | Action |
|---|---|
| **,** or **Shift+←** | One frame back |
| **.** or **Shift+→** | One frame forward |

Text fields keep these keys, and a dialog that does not contain the player blocks them. With
several players on screen the one you last clicked (or that holds focus) steps. On Linux the
native player steps the exact decoded frame (a step back decodes from the previous keyframe, so
it can take a moment on long clips). In the Windows app the frame rate comes from the same clip
inspection TVE Finish uses; the buttons stay disabled while it is unknown. The adopted input
video in Studio's preview steps too.

In Studio's preview a row under a finished or browsed video, **Use frame N:**, offers what the
current pipeline can do with a picture (first frame, last frame, reference, input …), the same
choices as the frame picker in Media Analysis. A click extracts exactly the frame on screen with
FFmpeg, copies it into Input (never replacing a file) and hands it to that action; nothing happens
before the click.

## Delete files

Right-click a file and choose **Delete…**, then review its name and confirm.
Every selectable tile carries its selection checkbox top-right (the star sits
top-left), so files can be picked without entering a mode; **Select files** stays
as a shortcut that also enables tile clicking for selection. Choose **Delete selected…**
for several files. **Select all** selects all matching eligible files
in the current listing, including files outside the visible virtualized rows.
**Clear selection** and **Done selecting** leave files intact. Inside select mode a plain or Ctrl click toggles a file and a Shift click takes the whole range to it; outside select mode a Ctrl/Cmd/Alt click on a tile starts selecting there. Changing folders,
media type, search or depth clears the selection so hidden matches are not deleted
accidentally. The confirmation lists every selected filename and its total count.

**Delete moves files to the system trash** by default: on Linux the freedesktop
trash (your home trash when the file is on the same drive, otherwise the drive's own
`.Trash-<uid>` folder), on Windows the Recycle Bin. DEAS never empties the trash; that
stays with you and your operating system. If a drive has no usable trash (for example a
mount where the trash folder cannot be created), those files are **not** deleted: a
second confirmation lists them and offers permanent deletion instead. To skip the trash
on purpose, tick **Delete permanently instead (cannot be undone)** in the confirmation;
it starts unticked every time.

**Recently deleted** (Library → Media toolbar) lists DEAS Input/Output media that are in
the trash, newest first (up to 500). On Linux, tick files and choose **Restore** to put
them back where they were; a missing folder inside Input/Output is recreated, and a
file that has meanwhile reappeared under the same name is never overwritten (restore
refuses; rename or move the new file first). **Open trash folder** opens the system
trash (file manager `trash:///` on Linux, the Recycle Bin on Windows). On Windows,
restore from the Recycle Bin itself.

Permanent deletion removes the original files from disk with no undo. Only regular files in the currently native-owned Input/Output roots
are eligible. External files, symbolic links/reparse paths, project-managed assets,
read-only files and media with JSON/TXT/XMP sidecars are rejected. This is not a
folder or model deletion tool. Up to 500 files may be selected per batch; narrow
the filter for larger folders. No generation or model scan is triggered.

Moving to the trash uses the same admission as permanent deletion (all paths validated
first, idle generation, identity checks right before the move); the file is moved
with a no-overwrite rename into the trash `files/` folder after its `.trashinfo`
record has reserved the name, and moved back if anything else appears under that name.

Native code blocks deletion while generation/preparation or RefMod export is active
and validates all paths before deleting any. An uncertain RefMod submission keeps
media deletion blocked; check the backend queue before restarting the app to clear
that uncertainty. If an OS/file-use error occurs after deletion starts, successful
files disappear and failed files remain selected with error details. On Linux a
private same-filesystem capture protects against filename replacement; a failed
no-overwrite rollback retains the file at the recovery location shown in the error.
Inspect that location and the original folder before retrying; never remove a
`.deas-delete-*` recovery directory blindly. This boundary does not isolate
malicious same-user processes or existing file writers. Native failures reach
shared Logs with fixed, rate-limited diagnostics that contain no filenames.
The browser snapshot and active Studio, Prompt Forge and TVE selections/previews
are cleared for removed files; recent-job history retains the original executed
intent and may report missing media when a deleted output is revisited. Deleting
a file does not delete its job.

On Windows, DEAS closes its admission/preflight and retained TVE inspection handles
before verifying deletion. A selected video currently borrowed by an active native
operation is blocked. If deletion fails, TVE inspection is restored only when the
same file still passes its identity/content checks. An old inspection of a file
whose contents changed is never attached to a replacement. A transient preview
handle is given a bounded wait to close; a file still held open is reported as
pending rather than successful. Success requires the name to be absent so a new
output can reuse it immediately.

Fixture tests use disposable files and mocked browser media. Linux/WebKitGTK and
Windows/WebView2 interactive acceptance remain separate from Chromium evidence.
