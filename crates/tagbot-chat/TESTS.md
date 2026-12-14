# Cobertura del chat

Ejecutar `cargo test -p tagbot-chat` desde la raíz. El transporte usa dobles locales.
Para regenerar los datos con el entorno de referencia, ejecutar desde la raíz

```sh
cd python-ref
PYTHONPATH=. $TAGBOT_PYTHON -B ../tools/golden/chat_reference.py
```

Hay 256 peticiones con hora de Lima y nonce fijos, además de 132 casos de descripción, línea de canal y cita.
Se comparan los hashes de 512 cuerpos HTTP generados por Python y Rust (128 de OpenAI y 128 de Claude
en cada modo normal, streaming y calentamiento). La prueba del calentamiento real con el servidor local
verifica además el prefijo y el límite de cero tokens.

De las 132 funciones de test_chat.py, 56 conservan el nombre en Chat y 16 se agrupan por comportamiento.
Otras 54 tienen prueba en AI, dos en Core y dos en Community. Quedan una garantía de tipos y el comando
about. Cada fila indica el destino principal. Si solo aparece el crate, la función Rust conserva el nombre.
Las pruebas agrupadas cubren el comportamiento indicado, sin reproducir necesariamente todos los datos
o aserciones de Python.

En el montaje con transporte simulado hay que verificar la ayuda según el servidor, la cuota y el adjunto
con Images, el envío bajo lock con Sealer, el veto con AIAdmin y la convivencia de las respuestas de Chat
y Agent. Aquí se comprueban los límites entre módulos con dobles y el filtro propio de Chat.

## test_chat.py

| Función Python | Cobertura |
|---|---|
| `test_calculator_evaluates_math` | `tagbot-ai` |
| `test_calculator_rejects_everything_else` | `tagbot-ai` |
| `test_split_message_respects_limits_and_code_fences` | `tagbot-ai` |
| `test_orphan_citations_are_removed_only_when_nothing_to_cite` | `tagbot-ai` |
| `test_citations_are_kept_when_there_are_sources_and_dropped_when_not` | `tagbot-ai` |
| `test_clean_answer_removes_thinking` | `tagbot-ai` |
| `test_plain_answer_sends_expected_request` | `tagbot-ai` |
| `test_images_use_the_vision_model_only` | `tagbot-ai` |
| `test_tool_loop_runs_local_tools_and_returns_results` | `tagbot-chat` |
| `test_fetch_url_blocks_private_addresses_without_breaking_the_chat` | `tagbot-chat` |
| `test_tool_rounds_are_capped` | `tagbot-chat` |
| `test_provider_errors_become_clear_messages` | `tagbot-ai` |
| `test_rate_limit_is_retried_once_then_reported` | `tagbot-ai` |
| `test_other_bad_requests_are_reported_with_the_provider_detail` | `tagbot-ai` |
| `test_empty_answer_is_retried_without_reasoning_then_reported` | `tagbot-chat` |
| `test_ask_answers_records_usage_and_marks_message` | `tagbot-chat` |
| `test_long_answers_are_split_and_slash_has_no_name_prefix` | `tagbot-chat` |
| `test_guards_unconfigured_disabled_empty_and_daily_limit` | `tagbot-chat` |
| `test_there_is_no_cooldown_and_messages_can_overlap` | `tagbot-chat` |
| `test_attachments_images_and_text_files` | `tagbot-chat` |
| `test_history_walks_the_reply_chain_and_uses_full_stored_answers` | `tagbot-chat` |
| `test_history_takes_known_messages_instead_of_asking_discord` | `tagbot-chat` |
| `test_converse_types_before_reading_the_channel_and_logs_timing` | `tagbot-chat` |
| `test_history_is_trimmed_and_starts_with_a_user_turn` | `tagbot-chat` |
| `test_listener_triggers_on_mention_or_reply_to_chat_answers_only` | `tagbot-chat` |
| `test_on_message_answers_and_reports_errors_as_embeds` | `tagbot-chat` |
| `test_commands_are_registered_for_prefix_and_slash` | `tagbot-chat` |
| `test_settings_and_store_helpers` | `tagbot-ai` |
| `test_system_prompt_has_the_persona_rules_and_memory` | `tagbot-ai` |
| `test_reasoning_option_is_configurable_and_degrades_gracefully` | `tagbot-chat` |
| `test_memory_storage_keeps_recent_exchanges_and_facts` | `tagbot-core` |
| `test_ago_formats_elapsed_time` | `tagbot-ai` |
| `test_notes_can_be_corrected_and_forgotten_by_talking` | `tagbot-chat` |
| `test_memory_menu_forgets_one_note_or_everything` | `tagbot-chat` |
| `test_facts_are_learned_in_the_background_from_the_persons_own_message` | `tagbot-chat` |
| `test_the_extractor_skips_only_very_short_messages` | `tagbot-ai` |
| `test_fact_parsing_is_tolerant_and_strict` | `tagbot-ai` |
| `test_failures_while_learning_never_reach_the_chat` | `tagbot-chat` |
| `test_memory_can_be_disabled_and_images_are_remembered_as_such` | `tagbot-chat` |
| `test_memory_and_forgetme_commands` | `tagbot-chat` |
| `test_channel_block_reads_people_and_bots_in_order` | `tagbot-chat` |
| `test_channel_block_is_bounded_by_messages_and_characters` | `tagbot-chat` |
| `test_a_missing_history_permission_is_logged_once_per_channel` | `tagbot-chat` |
| `test_converse_sends_channel_context_and_memory_to_the_model` | Chat · `test_context_is_delimited_data_and_only_the_current_message_asks`, `test_facts_are_learned_in_the_background_from_the_persons_own_message` |
| `test_the_bot_answers_when_called_by_name` | Chat · `test_listener_triggers_on_mention_or_reply_to_chat_answers_only` |
| `test_custom_bot_name_changes_the_trigger` | `tagbot-chat` |
| `test_help_mentions_memory_and_the_name_trigger` | `tagbot-community` |
| `test_lore_can_be_replaced_or_removed` | `tagbot-ai` |
| `test_fresh_information_questions_are_detected` | `tagbot-ai` |
| `test_a_404_is_reported_with_its_detail_and_not_as_saturation` | `tagbot-ai` |
| `test_stray_thinking_tags_never_reach_the_chat` | `tagbot-ai` |
| `test_reasoning_rejection_is_temporary` | `tagbot-chat` |
| `test_chat_messages_are_remembered_for_days_and_cost_is_summed` | `tagbot-core` |
| `test_answers_survive_a_restart_and_old_footers_are_still_understood` | `tagbot-chat` |
| `test_the_leading_meow_is_thinned_and_everyone_is_defanged` | `tagbot-ai` |
| `test_final_answers_are_polished` | `tagbot-chat` |
| `test_lore_and_safety_rules_are_in_the_prompt` | `tagbot-ai` |
| `test_daily_server_budget_stops_the_chat_until_midnight` | `tagbot-chat` |
| `test_chat_can_be_limited_to_some_channels` | `tagbot-chat` |
| `test_mentions_outside_allowed_channels_are_ignored_silently` | Chat · `test_chat_can_be_limited_to_some_channels` |
| `test_about_shows_the_chat_and_search_provider` | Montaje con Tags. El comando about pertenece a ese módulo. |
| `test_managers_can_still_mention_the_bot_in_restricted_channels` | Chat · `test_chat_can_be_limited_to_some_channels` |
| `test_scrub_removes_invisible_characters_and_forged_tags` | `tagbot-ai` |
| `test_names_are_made_safe_for_the_prompt` | `tagbot-ai` |
| `test_instruction_like_text_is_detected` | `tagbot-ai` |
| `test_normal_chat_is_not_mistaken_for_an_injection` | `tagbot-ai` |
| `test_context_is_delimited_data_and_only_the_current_message_asks` | `tagbot-chat` |
| `test_attacks_in_the_chat_arrive_as_marked_data_and_never_as_memory` | Chat · `test_context_is_delimited_data_and_only_the_current_message_asks`, `test_facts_are_learned_in_the_background_from_the_persons_own_message` |
| `test_the_current_message_is_never_filtered_only_context_is` | Chat · `test_context_is_delimited_data_and_only_the_current_message_asks`, `test_facts_are_learned_in_the_background_from_the_persons_own_message` |
| `test_external_content_is_fenced_and_neutralized_in_the_tool_result` | Chat · `test_tool_loop_runs_local_tools_and_returns_results`, `test_external_text_arrives_whole_inside_its_block` |
| `test_external_text_arrives_whole_inside_its_block` | `tagbot-chat` |
| `test_focus_defaults_are_small` | `tagbot-ai` |
| `test_memory_block_is_short_and_sanitized` | `tagbot-chat` |
| `test_reply_chain_is_sanitized_and_transcribed` | `tagbot-chat` |
| `test_speaker_lines_cannot_pose_as_the_system` | `tagbot-ai` |
| `test_hard_questions_get_a_little_reasoning_and_chit_chat_does_not` | `tagbot-ai` |
| `test_thinking_blocks_are_never_shown` | `tagbot-ai` |
| `test_only_hard_questions_get_medium_reasoning` | `tagbot-chat` |
| `test_hard_reasoning_follows_the_settings` | Chat · `test_empty_answer_is_retried_without_reasoning_then_reported`, `test_reasoning_option_is_configurable_and_degrades_gracefully` |
| `test_a_hard_question_whose_reasoning_eats_the_answer_is_retried_with_less` | Chat · `test_empty_answer_is_retried_without_reasoning_then_reported`, `test_reasoning_option_is_configurable_and_degrades_gracefully` |
| `test_more_questions_about_the_present_force_a_search` | `tagbot-ai` |
| `test_timeless_questions_do_not_force_a_search` | `tagbot-ai` |
| `test_calculator_has_more_functions` | `tagbot-ai` |
| `test_calculator_gives_big_integers_their_magnitude` | `tagbot-ai` |
| `test_rules_tell_the_model_to_copy_tool_numbers` | `tagbot-ai` |
| `test_calculator_still_refuses_huge_or_invalid_inputs` | `tagbot-ai` |
| `test_date_math_is_exact` | `tagbot-ai` |
| `test_date_math_accepts_today_and_rejects_bad_input` | `tagbot-ai` |
| `test_date_math_tool_reaches_the_model_and_errors_are_explained` | `tagbot-chat` |
| `test_the_prompt_says_how_to_answer_and_when_to_search` | `tagbot-ai` |
| `test_limits_were_raised` | `tagbot-ai` |
| `test_up_to_five_images_are_read` | `tagbot-chat` |
| `test_ask_with_one_image_sends_it_once` | `tagbot-chat` |
| `test_stamp_uses_spanish_weekdays` | `tagbot-ai` |
| `test_the_cacheable_prefix_never_changes_between_requests` | `tagbot-ai` |
| `test_cached_tokens_are_counted_and_logged` | `tagbot-ai` |
| `test_replying_to_a_bots_embed_gives_the_model_its_text` | Chat · `test_replying_to_a_notice_shows_the_notice` |
| `test_own_tag_results_in_a_reply_chain_are_read_and_notices_are_not` | `tagbot-chat` |
| `test_bot_text_is_data_too` | Chat · `test_context_is_delimited_data_and_only_the_current_message_asks`, `test_facts_are_learned_in_the_background_from_the_persons_own_message` |
| `test_helpers_read_embeds_attachments_and_notices` | `tagbot-ai` |
| `test_only_questions_to_the_bot_survive_from_commands` | Chat · `golden_describe_channel_line_and_quoted_text`, `test_channel_block_reads_people_and_bots_in_order` |
| `test_bot_lines_are_marked_and_cannot_pose_as_the_system` | `tagbot-ai` |
| `test_the_rules_explain_how_to_read_the_channel` | `tagbot-ai` |
| `test_the_log_says_how_much_context_arrived` | Chat · `test_converse_types_before_reading_the_channel_and_logs_timing` |
| `test_the_chunks_of_one_long_answer_count_once` | Chat · `test_context_marks_ages_replies_and_my_answers_and_skips_repeated_messages` |
| `test_real_discord_messages_with_only_an_embed_are_read` | Chat · `golden_describe_channel_line_and_quoted_text`, `test_channel_block_reads_people_and_bots_in_order` |
| `test_fresh_questions_force_the_native_search_on_the_first_round_only` | `tagbot-chat` |
| `test_forcing_is_skipped_without_search_and_degrades_if_the_model_rejects_it` | `tagbot-chat` |
| `test_native_search_sources_are_shown_and_inline_links_are_removed` | `tagbot-ai` |
| `test_the_api_request_is_stateless_and_carries_the_tool_round_trip` | `tagbot-ai` |
| `test_the_fallback_model_is_used_when_the_main_one_does_not_respond` | `tagbot-chat` |
| `test_latex_in_the_answer_is_turned_into_plain_text` | `tagbot-chat` |
| `test_unit_conversion_and_randomness_tools` | `tagbot-ai` |
| `test_tag_tools_read_tags_rankings_and_stats` | `tagbot-chat` |
| `test_discord_tools_need_a_discord_context` | Garantía del tipo. Las herramientas solo se ejecutan desde un Request con Context de Discord. |
| `test_server_and_user_info_tools` | `tagbot-chat` |
| `test_read_channel_filters_by_person_and_text` | `tagbot-chat` |
| `test_generate_image_tool_attaches_one_image_and_uses_the_image_quota` | `tagbot-chat` |
| `test_the_answer_with_an_image_is_sent_with_the_file` | Chat · `test_generate_image_tool_attaches_one_image_and_uses_the_image_quota` |
| `test_code_interpreter_runs_are_counted_in_the_cost` | `tagbot-ai` |
| `test_context_marks_ages_replies_and_my_answers_and_skips_repeated_messages` | `tagbot-chat` |
| `test_images_of_the_replied_message_are_read` | `tagbot-chat` |
| `test_rules_explain_the_context_and_every_tool` | `tagbot-ai` |
| `test_links_in_the_message_are_read_before_asking` | `tagbot-chat` |
| `test_big_photos_shrink_to_what_the_model_uses` | `tagbot-chat` |
| `test_caret_has_power_precedence` | `tagbot-ai` |
| `test_calculator_rejects_non_real_or_oversized_results` | `tagbot-ai` |
| `test_the_replied_message_arrives_whole_even_if_the_channel_cuts_it` | `tagbot-chat` |
| `test_replying_to_a_notice_shows_the_notice` | `tagbot-chat` |
| `test_bot_help_lists_only_real_commands` | `tagbot-community` |
| `test_an_answer_with_internal_marks_is_asked_again` | `tagbot-chat` |
| `test_the_time_is_the_servers` | `tagbot-ai` |

## test_claude.py

| Función Python | Cobertura |
|---|---|
| `test_the_anthropic_key_switches_ask_to_claude_opus` | `tagbot-ai` |
| `test_images_keep_their_own_openai_models` | Configuración de Images. Fuera de la conversación y el streaming. |
| `test_the_prompt_names_claude_and_only_its_tools` | `tagbot-ai` |
| `test_plain_answer_sends_a_clean_messages_request` | `tagbot-ai` |
| `test_hard_questions_get_medium_effort` | `tagbot-ai` |
| `test_one_hour_cache_writes_cost_double` | `tagbot-ai` |
| `test_without_search_python_comes_from_code_execution` | `tagbot-ai` |
| `test_tool_rounds_send_back_claudes_blocks_unchanged` | `tagbot-chat` |
| `test_the_last_round_keeps_tools_defined_but_unusable` | `tagbot-ai` |
| `test_paused_searches_are_resumed` | `tagbot-ai` |
| `test_images_are_sent_as_base64_blocks` | `tagbot-ai` |
| `test_refusals_and_cut_answers_are_explained` | `tagbot-ai` |
| `test_api_errors_become_clear_messages` | `tagbot-ai` |
| `test_fact_extraction_also_uses_claude` | `tagbot-chat` |
| `test_translation_merges_turns_and_rebuilds_tool_calls_without_raw` | `tagbot-ai` |
| `test_the_answer_streams_into_one_message_that_ends_complete` | `tagbot-chat` |
| `test_a_failed_answer_removes_the_half_written_message` | `tagbot-chat` |
| `test_the_cache_is_renewed_with_the_same_prefix_and_no_output` | `tagbot-chat` |
| `test_the_cache_is_only_kept_warm_while_the_chat_is_used` | `tagbot-chat` |

## test_web.py · casos de chat

| Función Python | Cobertura |
|---|---|
| `test_tool_results_can_carry_images_for_claude` | `tagbot-chat` |
| `test_a_gif_from_the_discord_picker_reaches_the_ai_as_frames` | `tagbot-chat` |
| `test_gif_attachments_larger_than_the_old_limit_are_read` | `tagbot-chat` |

## test_ai_guilds.py · casos de chat

| Función Python | Cobertura |
|---|---|
| `test_ai_only_works_in_the_allowed_server` | `tagbot-chat` |
| `test_mentions_and_agent_replies_are_ignored_elsewhere` | Chat · test_ai_only_works_in_the_allowed_server. La parte de Agent corresponde a su módulo. |
| `test_everything_is_allowed_without_a_list` | Chat · configuración predeterminada de las pruebas de activadores. |

## test_aiadmin.py · casos de chat

| Función Python | Cobertura |
|---|---|
| `test_banned_people_cannot_use_any_ai_feature` | `tagbot-chat` |
| `test_mentions_and_agent_replies_from_banned_people_are_ignored` | Chat · test_banned_people_cannot_use_any_ai_feature. La parte de Agent corresponde a su módulo. |
