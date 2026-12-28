//! Which native commands the browser may call (project rules §11).
//!
//! This table is the boundary. A command that is not in it cannot be called, and the tests fail
//! when the desktop registers one that is missing here. Before moving a command to `read`,
//! `change` or `host`, check every argument: paths, addresses and names of files come from
//! outside. `root` and `baseUrl` are compared with the open environment and its backend first.
use deas_headless::call::Handler;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Class {
    Read,
    Change,
    Host,
    /// Known, but refused; the word tells the interface why.
    Refused(&'static str),
}

pub struct Command {
    pub name: &'static str,
    pub class: Class,
    pub run: Option<Handler>,
    /// Argument names, for the review tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub args: &'static [&'static str],
}

macro_rules! callable {
    ($class:expr, $($part:ident)::+) => {
        Command {
            name: last_name(stringify!($($part)::+)),
            class: $class,
            run: Some(crate::$($part)::+::run),
            args: crate::$($part)::+::ARGS,
        }
    };
}
macro_rules! refused {
    ($reason:literal, $name:ident) => {
        Command {
            name: stringify!($name),
            class: Class::Refused($reason),
            run: None,
            args: &[],
        }
    };
}
macro_rules! entry {
    (read $($name:tt)+) => { callable!(Class::Read, $($name)+) };
    (change $($name:tt)+) => { callable!(Class::Change, $($name)+) };
    (host $($name:tt)+) => { callable!(Class::Host, $($name)+) };
    (files $name:ident) => { refused!("pathsNotConfined", $name) };
    (address $name:ident) => { refused!("addressNotChecked", $name) };
    (secret $name:ident) => { refused!("containsSecret", $name) };
    (code $name:ident) => { refused!("hostCommands", $name) };
    (desktop $name:ident) => { refused!("desktopOnly", $name) };
}
macro_rules! commands {
    ($($class:ident { $($($part:ident)::+,)* })*) => {
        fn all() -> Vec<Command> {
            vec![$($(entry!($class $($part)::+),)*)*]
        }
    };
}

/// `a :: b` as `stringify!` prints it, down to `b`.
fn last_name(path: &'static str) -> &'static str {
    path.rsplit(':').next().unwrap_or(path).trim()
}

pub fn find(name: &str) -> Option<&'static Command> {
    static INDEX: std::sync::OnceLock<std::collections::HashMap<&'static str, Command>> =
        std::sync::OnceLock::new();
    INDEX
        .get_or_init(|| {
            all()
                .into_iter()
                .map(|command| (command.name, command))
                .collect()
        })
        .get(name)
}

#[cfg(test)]
pub fn names(class: Class) -> Vec<&'static str> {
    all()
        .iter()
        .filter(|command| command.class == class)
        .map(|command| command.name)
        .collect()
}

commands! {
    // Look something up.
    read {
        inspect_backend,
        agent_api::settings_bridge::native_agent_defaults_read,
        native_audio_enhance_capabilities,
        native_audio_enhance_install_status,
        native_auth_status,
        native_auth_verify,
        native_backend_gpus,
        native_backend_status,
        native_backend_test,
        forge::assistant::native_chat_get,
        forge::assistant::native_chat_list,
        forge::assistant::native_chat_settings,
        native_comfy_previous,
        native_detect_hardware,
        native_dial_catalog,
        native_dial_make_status,
        native_dial_preset_load,
        native_dial_presets,
        native_download_catalog,
        native_download_status,
        native_environment_info,
        native_expand_wildcard_packs,
        forge::picker::native_forge_character_traits,
        forge::randomizer::native_forge_randomizer_list,
        forge::randomizer::native_forge_randomizer_roll,
        forge::picker::native_forge_tag_search,
        forge::engine::native_forge_targets,
        grid_store::native_grid_list,
        grid_store::native_grid_open,
        native_h3_refmod_contents,
        native_h3_refmod_decode_status,
        native_h3_refmod_status,
        native_h3_refmods,
        native_h3_session,
        native_install_defaults,
        native_install_status,
        native_installed_app_version,
        native_job_current,
        native_job_output,
        native_job_status,
        native_jobs_history,
        native_jobs_history_outputs,
        native_llm_models,
        native_logs,
        native_logs_file,
        native_logs_file_entries,
        native_ltx_session,
        native_media_index_status,
        native_media_trash_list,
        native_model_scan_status,
        native_monitoring_sample,
        movie_store::native_movie_list,
        movie_store::native_movie_open,
        native_negotiate_api,
        native_presets_read,
        tag_completion::native_prompt_tag_search,
        native_recipe_prerequisites,
        native_repo_stars,
        native_settings_read,
        spellcheck::native_spellcheck_check,
        spellcheck::native_spellcheck_status,
        spellcheck::native_spellcheck_suggest,
        native_startup_read,
        native_theme_folders,
        native_theme_packs,
        native_theme_read,
        native_torch_update_check,
        native_tve_finish_status,
        native_update_check,
        video_assembly::native_video_assembly_status,
        native_wildcard_choices,
        native_wildcard_library,
        native_wildcard_packs,
        native_workbench_current,
        native_workbench_poll,
    }
    // Change DEAS's own data, or steer its jobs.
    change {
        agent_api::settings_bridge::native_agent_defaults_write,
        analysis::native_analysis_cancel,
        analysis_describe::native_analysis_describe_cancel,
        analysis::native_analysis_stage,
        native_audio_enhance_cancel,
        forge::assistant::native_chat_cancel,
        forge::assistant::native_chat_delete,
        forge::assistant::native_chat_free_llm,
        forge::assistant::native_chat_pin,
        forge::assistant::native_chat_rename,
        forge::assistant::native_chat_render_result,
        native_dial_preset_save,
        native_download_cancel,
        native_download_clear_queue,
        native_download_resume,
        native_download_start,
        native_download_start_queue,
        forge::engine::native_forge_cancel,
        native_free_memory,
        grid_store::native_grid_delete,
        grid_store::native_grid_save,
        jobs_clip_refine::native_h3_draft_delete,
        native_h3_refmod_cancel,
        native_h3_refmod_keep,
        native_h3_video_prepare,
        native_job_submit,
        native_llm_cancel,
        native_logs_beginner_error,
        native_logs_comfy_drop_error,
        native_logs_continuity_join_notice,
        native_logs_history_error,
        native_logs_library_error,
        native_logs_media_playback_error,
        native_logs_movie_notice,
        native_logs_people_image_error,
        native_logs_prompt_notes_error,
        native_logs_reference_media_error,
        native_logs_window_error,
        native_mask_upload,
        native_media_index_cancel,
        native_media_paste,
        native_media_save_derived,
        native_media_star_notice,
        native_media_trash_restore,
        agent_api::settings_bridge::native_memory_write,
        movie_store::native_movie_keep_draft,
        movie_store::native_movie_remove,
        movie_store::native_movie_save,
        movie_song_words::native_movie_words_cancel,
        native_presets_invalid,
        native_presets_write,
        native_project_close,
        native_project_close_notice,
        native_project_save,
        tag_completion::native_prompt_tag_remove,
        native_remove_wildcard_pack,
        native_repo_star,
        native_theme_write,
        native_tve_finish_cancel,
        native_update_docs,
        video_assembly::native_video_assembly_cancel,
        native_video_post_upload,
        native_wildcard_build,
        native_workbench_cancel_pending,
        native_workbench_interrupt_running,
        native_workbench_stop,
        native_workbench_withdraw,
    }
    // Install, start and stop programs, or change keys: needs the password again.
    host {
        native_audio_enhance_install,
        native_audio_enhance_install_cancel,
        native_auth_remove,
        native_auth_restore,
        native_auth_set,
        native_backend_set_gpu,
        native_backend_start,
        native_backend_stop,
        native_install_cancel,
        native_install_open,
        native_install_repair,
        native_install_start,
        native_install_update,
        spellcheck::native_spellcheck_install,
        native_startup_write,
        native_tool_install,
    }
    // Takes paths, which are not confined to approved folders yet (PLAN B-01d).
    files {
        native_analysis_convert,
        native_analysis_describe,
        native_analysis_frame,
        native_analysis_frames_open,
        native_analysis_overview,
        native_analysis_setup,
        native_analysis_tag,
        native_auto_refine,
        native_chat_context,
        native_chat_send,
        native_dial_make_models,
        native_dial_make_submit,
        native_download_plan,
        native_environment_move,
        native_files_present,
        native_forge,
        native_forge_layout_rewrite,
        native_forge_reference_readback,
        native_forge_revise,
        native_forge_write,
        native_grid_check,
        native_grid_export,
        native_grid_finish,
        native_grid_video,
        native_h3_refmod_decode,
        native_h3_refmod_submit,
        native_input_upload,
        native_install_plan,
        native_install_unfinished,
        native_job_prepare,
        native_llm_generate,
        native_media_audio_peaks,
        native_media_copy_in,
        native_media_delete,
        native_media_describe,
        native_media_filmstrip,
        native_media_folder_create,
        native_media_folder_rename,
        native_media_index_get,
        native_media_index_query,
        native_media_index_scan,
        native_media_index_set,
        native_media_list,
        native_media_metadata,
        native_media_move,
        native_media_reference_thumbnail,
        native_media_star,
        native_media_star_status,
        native_media_thumbnail,
        native_media_trash,
        native_media_unstar,
        native_model_edit_lora,
        native_model_family_write,
        native_model_family_write_many,
        native_model_files_change,
        native_model_info,
        native_model_link,
        native_model_scan_start,
        native_model_stamps,
        native_models_civitai_ids,
        native_models_reachable,
        native_models_scan,
        native_movie_check,
        native_movie_mix,
        native_movie_music_info,
        native_movie_song_lyrics,
        native_movie_song_map,
        native_movie_song_words,
        native_movie_stitch,
        native_movie_words_setup,
        native_movie_words_status,
        native_music_source_check,
        native_prompt_tag_sources,
        native_settings_move,
        native_settings_write,
        native_tve_finish_inspect,
        native_tve_finish_plan,
        native_tve_finish_preview,
        native_video_assembly_plan,
        native_video_assembly_preview,
        native_video_post_inspect_path,
        native_workbench_run,
    }
    // Takes an address to contact, which is not checked against internal ones yet (B-01c).
    address {
        native_chat_settings_write,
        native_download_browse,
        native_download_import_catalog,
    }
    // Shows or takes a saved key together with other settings (B-01c separates them).
    secret {
        native_agent_settings_read,
        native_agent_settings_write,
        native_llm_read,
        native_llm_write,
    }
    // Holds commands the host runs; whoever sets them owns the machine.
    code {
        native_agent_guard_read,
        native_agent_guard_write,
    }
    // Opens a window, a file dialog or a program on the host.
    desktop {
        native_analysis_frames_save,
        native_analysis_pick,
        native_app_restart,
        native_app_update,
        native_audio_enhance_export,
        native_h3_video_upload,
        native_import_wildcard_pack,
        native_job_export,
        native_json_open,
        native_json_save,
        native_logs_export,
        native_media_export_clean,
        native_media_export_clean_many,
        native_media_index_restore,
        native_media_reveal,
        native_media_trash_open,
        native_movie_pick_music,
        native_open_civitai_creator,
        native_open_civitai_model,
        native_open_releases,
        native_open_repo,
        native_open_token_page,
        native_open_web_page,
        native_pick_directory,
        native_project_create,
        native_project_export_package,
        native_project_import_image,
        native_project_import_package,
        native_project_open,
        native_prompt_tag_import,
        native_recipe_profile_export,
        native_recipe_profile_import,
        native_startup_phase,
        native_startup_ready,
        native_theme_editor,
        native_tve_finish_pick_watermark,
        native_tve_finish_start,
        native_video_assembly_start,
        native_video_open,
        native_video_post_inspect,
        native_video_update,
        native_videos_pick,
        native_window_read,
        native_window_write,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_desktop_command_is_classified_once_and_nothing_else_is_listed() {
        let source = include_str!("../main.rs");
        let list = source.split("generate_handler![").nth(1).unwrap();
        let list = list.split("])").next().unwrap();
        let desktop: BTreeSet<&str> = list
            .split(',')
            .filter_map(|path| path.trim().rsplit("::").next())
            .filter(|name| !name.is_empty())
            .collect();
        let table = all();
        let listed: BTreeSet<&str> = table.iter().map(|command| command.name).collect();
        assert_eq!(listed.len(), table.len(), "a command is listed twice");
        assert!(desktop.len() > 280);
        assert_eq!(
            listed, desktop,
            "classify every command in server/commands.rs"
        );
    }

    /// A tripwire for a new argument in an open command, not a proof that the others are safe.
    #[test]
    fn no_open_command_takes_a_path_or_address() {
        // A theme's folder and file name are confined by `theme_target`.
        let checked = ["native_theme_read", "native_theme_write"];
        for command in all().iter().filter(|command| command.run.is_some()) {
            for argument in command.args {
                let word = argument.to_ascii_lowercase();
                let suspicious = [
                    "path",
                    "folder",
                    "dir",
                    "file",
                    "url",
                    "origin",
                    "models",
                    "parent",
                    "target",
                    "destination",
                    "intent",
                ]
                .iter()
                .any(|part| word.contains(part));
                let allowed = checked.contains(&command.name)
                    || word == "baseurl"
                    || matches!(
                        (command.name, *argument),
                        // Binds a key to an address, contacts nothing.
                        ("native_auth_set" | "native_auth_restore", "origin")
                            // The model family a search is for.
                            | ("native_forge_tag_search" | "native_prompt_tag_search", "target")
                            | ("native_forge_character_traits", "target")
                            // A name in ComfyUI's input folder, passed to the backend.
                            | ("native_h3_video_prepare", "filename")
                    );
                assert!(!suspicious || allowed, "{} takes {argument}", command.name);
            }
        }
    }
}
