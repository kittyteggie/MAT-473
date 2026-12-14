# Pruebas de Tags

Los comandos pasan por `Bot::dispatch` o, cuando se simulan clics simultáneos, por `submit` e `idle`. SQLite se abre en memoria. Los dobles de Help, Images y Sealer prueban la conexión con esas interfaces. La prueba estadística usa una semilla fija y la función de selección de la ronda.

La columna Rust indica dónde está la prueba del mismo nombre. Las demás entradas indican a qué parte del montaje corresponden.

## test_bot.py

| Prueba | Rust |
| --- | --- |
| `test_slash_show_and_import_attachment_registered` | `tests/cases/commands.rs` |
| `test_prefix_import_parses_attachment_and_replace_flag` | `tests/cases/commands.rs` |
| `test_show_imported_tag_and_native_tag` | `tests/cases/commands.rs` |
| `test_tag_upload_limit` | `tests/cases/media.rs` |
| `test_imported_embed_has_old_and_alias_keeps_it` | `tests/cases/commands.rs` |
| `test_import_denied_without_manage_guild_before_reading_file` | `tests/cases/commands.rs` |
| `test_import_command_reports_success_and_old` | `tests/cases/commands.rs` |
| `test_nsfw_cannot_be_bypassed_through_alias_chain_or_nested_call` | `tests/cases/commands.rs` |
| `test_private_messages_rejected` | `tests/cases/commands.rs` |
| `test_prefix_quoted_names_are_parsed_without_literal_quotes` | `tests/cases/commands.rs` |
| `test_imported_attach_runs_through_show_with_real_download` | `tests/cases/media.rs` |
| `test_slash_show_answers_directly_when_the_tag_is_quick` | `tests/cases/media.rs` |
| `test_slash_show_defers_when_the_tag_is_slow` | `tests/cases/media.rs` |
| `test_prefix_dispatch_executes_imported_attach` | `tests/cases/media.rs` |
| `test_prefix_list_sends_working_buttons` | `tests/cases/menus.rs` |
| `test_slash_list_uses_same_navigation_and_starting_page` | `tests/cases/menus.rs` |
| `test_search_pages_contain_only_casefolded_matches` | `tests/cases/menus.rs` |
| `test_list_invalid_page_is_reported_before_sending` | `tests/cases/menus.rs` |
| `test_autocomplete_scoped_filtered_and_limited` | `tests/cases/menus.rs` |
| `test_autocomplete_dispatch_uses_registered_cog_callback` | `tests/cases/menus.rs` |
| `test_info_alias_inherits_old_and_nsfw` | `tests/cases/menus.rs` |
| `test_raw_uses_notsobot_layout_and_shows_source_visibly` | `tests/cases/menus.rs` |
| `test_raw_empty_and_oversized_sources` | `tests/cases/menus.rs` |
| `test_prefix_create_accepts_only_an_attachment` | `tests/cases/commands.rs` |
| `test_prefix_create_keeps_text_and_attachment` | `tests/cases/commands.rs` |
| `test_create_without_text_or_attachment_explains_what_is_missing` | `tests/cases/commands.rs` |
| `test_mine_and_reserved_names` | `tests/cases/commands.rs` |
| `test_slash_commands_register_with_valid_parameters` | `tests/cases/commands.rs` |
| `test_backup_loop_makes_one_daily_copy` | App y binario, copias |
| `test_error_while_showing_a_tag_names_the_tag` | `tests/cases/commands.rs` |
| `test_slash_error_names_the_tag_and_unknown_tag_uses_typed_name` | `tests/cases/commands.rs` |
| `test_errors_outside_show_have_no_tag_and_missing_arguments_show_usage` | `tests/cases/commands.rs` |
| `test_default_prefix_is_comma_and_bot_does_not_use_markdown_bold` | Community, contenido de la ayuda |
| `test_help_and_confirmations_are_embeds_without_bold` | `tests/cases/commands.rs` |
| `test_replies_reference_the_command_message_but_slash_does_not` | `tests/cases/commands.rs` |
| `test_info_and_raw_author_comes_from_member_or_notsobot_export` | `tests/cases/menus.rs` |
| `test_append` | `tests/cases/commands.rs` |
| `test_about_reports_status` | `tests/cases/commands.rs` |
| `test_save_as_tag_menu_opens_prefilled_modal_and_creates_the_tag` | `tests/cases/commands.rs` |
| `test_add_replying_to_a_message_saves_its_text` | `tests/cases/commands.rs` |
| `test_add_replying_to_a_message_keeps_its_files` | `tests/cases/commands.rs` |
| `test_what_you_type_wins_over_the_replied_message` | `tests/cases/commands.rs` |
| `test_edit_and_append_also_use_the_replied_message` | `tests/cases/commands.rs` |
| `test_an_uncached_replied_message_is_fetched` | `tests/cases/commands.rs` |
| `test_a_deleted_or_unreadable_replied_message_is_explained` | `tests/cases/commands.rs` |
| `test_replied_embeds_forwards_and_empty_messages` | `tests/cases/commands.rs` |
| `test_slash_commands_ignore_the_reply_and_still_ask_for_content` | `tests/cases/commands.rs` |
| `test_help_mentions_replying_to_a_message` | Community, contenido de la ayuda |
| `test_search_lists_the_newest_tags_first_and_list_stays_alphabetical` | `tests/cases/menus.rs` |
| `test_guess_defaults_point_at_kert` | `tests/cases/games.rs` |
| `test_guess_shows_a_tag_without_its_name_or_author` | `tests/cases/games.rs` |
| `test_guess_picks_kerts_tags_half_the_time` | `src/guess.rs` |
| `test_guess_correct_answer_scores_once_and_reveals_the_author` | `tests/cases/games.rs` |
| `test_guess_wrong_answer_marks_the_choice_and_names_the_real_author` | `tests/cases/games.rs` |
| `test_guess_is_only_for_the_player_and_times_out_quietly` | `tests/cases/games.rs` |
| `test_guess_needs_tags_from_both_sides_and_hides_nsfw_ones` | `tests/cases/games.rs` |
| `test_guess_skips_tags_that_cannot_be_shown_and_can_be_disabled` | `tests/cases/games.rs` |
| `test_guess_is_registered_and_documented` | `tests/cases/games.rs` |
| `test_rs_sends_a_random_tag_with_feed_buttons` | `tests/cases/games.rs` |
| `test_rs_keeps_going_in_the_same_message_and_can_go_back` | `tests/cases/games.rs` |
| `test_rs_never_repeats_the_tag_it_just_showed` | `tests/cases/games.rs` |
| `test_rs_confirms_the_click_first_when_the_next_tag_is_slow` | `tests/cases/games.rs` |
| `test_rs_only_answers_to_whoever_opened_it_and_expires_quietly` | `tests/cases/games.rs` |
| `test_rs_skips_tags_that_cannot_be_shown` | `tests/cases/games.rs` |
| `test_rs_filters_nsfw_tags_by_channel_and_needs_tags` | `tests/cases/games.rs` |
| `test_rs_is_random_and_reserved` | `tests/cases/games.rs` |
| `test_rs_has_vote_buttons_that_work_like_reddit` | `tests/cases/games.rs` |
| `test_anyone_can_vote_on_a_random_tag_but_not_change_it` | `tests/cases/games.rs` |
| `test_rs_votes_go_to_the_tag_on_screen_and_scores_follow_the_navigation` | `tests/cases/games.rs` |
| `test_storage_votes_toggle_switch_and_stay_per_person` | Core, votos |
| `test_storage_vote_ranking_orders_filters_and_survives_the_trash` | Core, votos |
| `test_every_tag_shown_carries_persistent_vote_buttons` | `tests/cases/games.rs` |
| `test_vote_buttons_are_registered_and_rebuilt_from_the_custom_id` | `tests/cases/games.rs` |
| `test_voting_from_a_tag_message_updates_the_score_for_everyone` | `tests/cases/games.rs` |
| `test_voting_on_a_deleted_tag_or_outside_a_server_does_nothing` | `tests/cases/games.rs` |
| `test_aliases_vote_for_their_target_and_votes_reach_the_ranking` | `tests/cases/games.rs` |
| `test_the_guess_game_keeps_its_own_buttons_and_rate_is_gone` | `tests/cases/games.rs` |
| `test_a_click_travels_the_real_discord_dispatch_path_to_the_vote_button` | `tests/cases/games.rs` |
| `test_backup_loop_survives_sqlite_errors` | App y binario, copias |

## test_menus.py

| Prueba | Rust |
| --- | --- |
| `test_info_only_offers_what_each_person_can_do` | `tests/cases/menus.rs` |
| `test_info_edits_renames_copies_and_restores` | `tests/cases/menus.rs` |
| `test_info_marks_locks_transfers_and_claims` | `tests/cases/menus.rs` |
| `test_edit_and_remove_can_be_undone` | `tests/cases/menus.rs` |
| `test_list_has_views_and_a_trash_to_recover_from` | `tests/cases/menus.rs` |
| `test_search_also_looks_inside_tags_without_repeating` | `tests/cases/menus.rs` |
| `test_settings_panel_changes_everything_and_checks_permissions` | Community, ajustes y uso |
| `test_bot_admins_only_get_the_goal` | Community, ajustes y uso |
| `test_usage_is_in_one_place` | Community, ajustes y uso |

## test_media_cache.py

| Prueba | Rust |
| --- | --- |
| `test_the_key_ignores_the_signature_but_not_the_file` | Net y App, caché y reintentos |
| `test_the_same_discord_file_is_downloaded_once_for_every_tag` | Net y App, caché y reintentos |
| `test_two_shows_at_once_share_one_download` | `tests/cases/media.rs` |
| `test_other_hosts_are_never_shared` | Net y App, caché y reintentos |
| `test_the_cache_keeps_to_its_budget` | Net y App, caché y reintentos |
| `test_the_next_random_tag_is_ready_before_it_is_asked_for` | `tests/cases/media.rs` |
| `test_all_tag_urls_are_refreshed_in_batches_and_reused` | `tests/cases/media.rs` |
| `test_failed_cached_signature_is_renewed_once` | Net y App, caché y reintentos |
| `test_network_failure_does_not_skip_later_refresh_batches` | Net y App, caché y reintentos |

## test_adaptation.py

| Prueba | Rust |
| --- | --- |
| `test_notsobot_advanced_contracts` | Engine, intérprete |
| `test_uuid_v7_and_single_evaluation` | Engine, intérprete |
| `test_mentioned_user_context_does_not_need_a_network_adapter` | `tests/cases/commands.rs` |
| `test_text_file_and_rename_preserve_the_bytes` | `tests/cases/commands.rs` |
| `test_persistent_variables_survive_restart_and_remain_per_tag_and_scope` | `tests/cases/commands.rs` |
| `test_async_engine_executes_sqlite_and_callbacks_on_the_original_thread` | App y Core, ejecución en trabajadores de Rust |
| `test_public_http_does_not_expose_the_host_or_private_network` | Net, transporte y límites |
| `test_private_url_rejected_without_making_a_request` | Net, transporte y límites |
| `test_import_real_http_download_and_file_presentation` | `tests/cases/media.rs` |
| `test_request_matches_notsobot_data_contract_and_preserves_pipes` | `tests/cases/media.rs` |
| `test_text_from_html_and_nested_request` | `tests/cases/media.rs` |
| `test_oversize_download_with_and_without_content_length` | Net, transporte y límites |
| `test_oversize_attachment_is_linked_without_losing_tag_text` | `tests/cases/media.rs` |
| `test_redirect_to_private_target_is_blocked` | Net, transporte y límites |
| `test_expired_discord_url_is_refreshed_before_download` | `tests/cases/media.rs` |
| `test_regex_timeout_and_loop_bounds` | Engine, intérprete |
| `test_file_limit_and_exit_clean_up` | Engine, intérprete |

## Alcance y reproducción

Las pruebas con ayuda comprueban el registro y la delegación. En el montaje completo revisar el texto del proveedor de Community, las respuestas selladas de UwuLock, las cuotas del proveedor de imágenes y los votos compartidos con la web. La prueba de variables reinicia el bot conservando el Store en memoria. Las descargas de prueba con red usan solo un servidor local con redirección. El resto utiliza un doble de TagHttp. El ciclo de renovación se ensaya con dos READY y un adelanto del reloj de Tokio de doce horas.

Desde la raíz, con el directorio de compilación asignado en PORTING.md, ejecutar los siguientes comandos.

```sh
cargo test -p tagbot-tags
cargo clippy -p tagbot-tags --all-targets -- -D warnings
cargo fmt -p tagbot-tags --check
cargo bench -p tagbot-tags --profile dev --bench dispatch -- --quick
```

Desde python-ref, con el intérprete del entorno de desarrollo de la referencia se regeneran los casos y se mide el bot original.

```sh
PYTHONPATH=. python -B ../crates/tagbot-tags/tests/golden/reference.py
PYTHONPATH=. python -B ../crates/tagbot-tags/benches/reference.py
```

El corpus contiene 200 presentaciones y 120 respuestas guardadas. Los dos bancos miden el análisis del prefijo, la ejecución, la presentación con votos y el registro de usos sobre la misma entrada. El de Python sustituye el envío del contexto y el de Rust registra el cuerpo preparado. Ambos excluyen la red, el multipart y la subida a Discord. En Rust se puede comparar el acierto directo de caché con el que pasa por el motor por llevar Content-Disposition.
