# Pruebas de Images y Media

Ejecutar `cargo test -p tagbot-visual` desde la raíz. Discord usa el transporte de
prueba. El proveedor de imágenes y el extractor de vídeo usan servidores locales.
Se necesitan ffmpeg y ffprobe. El caso `download_with_local_extractor` usa la
instalación de yt-dlp del entorno de desarrollo de PORTING.md si existe.

Para regenerar los 466 casos diferenciales de fuentes, nombres y mensajes de
error, ejecutar desde `python-ref` el siguiente comando.

```sh
PYTHONPATH=. $TAGBOT_PYTHON -B ../tools/golden/visual_reference.py
```

## Alcance de la integración

Se despachan los 16 efectos de la tabla de Python con archivos reales, más los
alias con texto vacío y con una descarga fallida. El catálogo no contiene
`mediainfo`. Los tags pasan por `render_async` y `TagServices`. Para chat se
llama a la interfaz `Images` que resolverá el cog. En ambos casos se usa el
Store real en memoria y se inspeccionan las peticiones al proveedor local.

En el montaje completo quedan las comprobaciones de las páginas de ayuda de
`test_cogs_and_commands_are_registered_for_prefix_only` y
`test_commands_and_help_page`, pues las proporciona Community. Comprobar además
las invocaciones desde los cogs reales de Tags y Chat, el veto desde AIAdmin y
el envío sellado de archivos con UwuLock. El extractor local prueba la descarga,
la selección de formato y la entrega. No cubre cookies ni acceso a sitios reales.

## Casos portados con su nombre original

### test_images.py

- `test_imagine_generates_and_replies_with_an_embed_and_the_file`
- `test_imagine_shows_the_revised_prompt_and_has_no_options`
- `test_imagine_without_a_prompt_explains_how_to_use_it`
- `test_daily_limits_stop_the_requests_before_spending`
- `test_openai_errors_are_explained_and_the_reserved_image_is_returned`
- `test_commands_need_a_key_and_an_enabled_server`
- `test_the_dynamic_cooldown`
- `test_edit_sends_up_to_three_images_with_the_prompt`
- `test_edit_needs_an_image_and_a_prompt`
- `test_downloaded_files_must_be_real_png_jpg_or_webp_images`
- `test_mashup_merges_two_images`
- `test_interrogate_describes_an_image_and_alias_identify_exists`
- `test_plain_edit_reply_fetches_original_before_newer_image`
- `test_plain_edit_missing_reply_reference_never_uses_history`
- `test_edit_reply_is_primary_with_extra_sources`
- `test_edit_empty_reply_does_not_pick_an_unrelated_photo`
- `test_images_are_found_in_emojis_mentions_replies_history_and_avatars`
- `test_cogs_and_commands_are_registered_for_prefix_only`
- `test_the_image_functions_are_no_longer_pending`
- `test_edit_attaches_the_edited_image_from_a_url`
- `test_edit_takes_the_image_from_the_message_when_none_is_given`
- `test_imagine_and_the_url_variants_chain_inside_one_tag`
- `test_interrogate_identify_and_ocr_return_text`
- `test_tag_image_functions_share_the_limits_and_refund_failures`
- `test_a_tag_can_only_run_three_image_functions_and_needs_what_it_uses`
- `test_image_looks_at_the_replied_message_before_the_history`
- `test_chat_image_generates_or_edits_with_the_same_quota`
- `test_edit_uploads_big_images_reduced`
- `test_early_typing_does_not_hold_up_the_work`

### test_media.py

- `test_every_command_has_an_effect`
- `test_direct_media_and_message_media`
- `test_commands_and_help_page`
- `test_no_file_is_explained`
- `test_effect_from_attachment_end_to_end`
- `test_caption_recovers_discord_gif`
- `test_no_retry_for_permanent_errors_or_external_links`
- `test_effect_refuses_the_wrong_kind`
- `test_private_addresses_are_refused`
- `test_every_command_takes_only_free_text`
- `test_effect_through_the_real_command_parser`
- `test_files_that_could_read_the_server_are_refused`
- `test_text_effects_keep_emoji_and_mentions_as_text`
- `test_failed_command_does_not_spend_the_cooldown`
- `test_ytdlp_keeps_a_cache_next_to_the_database_and_fetches_fragments_in_parallel`
- `test_typing_starts_before_looking_for_the_file`

### test_ai_guilds.py

- `test_ai_only_works_in_the_allowed_server`

### test_aiadmin.py

- `test_banned_people_cannot_use_any_ai_feature`

Los cuatro casos restantes de test_images.py ya están en tagbot-imaging,
tagbot-core y tagbot-app. Los otros 19 de test_media.py están en tagbot-media.
El caso de caché se reparte entre la ruta junto a SQLite aquí y las opciones
del proceso en tagbot-media. Los dos casos de permisos se limitan a Images.
La política sin lista de servidores ya se comprueba en tagbot-app.
