//! French. Same keys as en.rs, written as French rather than translated word
//! for word. A no-break space keeps each colon on the line of the word before
//! it.

pub(super) const STRINGS: &[(&str, &str)] = &[
    // Command line
    (
        "usage",
        "Utilisation\u{a0}: {bin} [COMMANDE]\n\n\
         Sans commande, {name} ouvre sa fenêtre.\n\n\
         Commandes\u{a0}:\n\
         \x20 run     Faire les copies et les contrôles qui sont dus, puis quitter.\n\
         \x20         Le minuteur installé par {name} la lance toutes les heures.\n\
         \x20 status  Afficher l’état en JSON. Code de sortie\u{a0}: 0 à jour, 10 en attente,\n\
         \x20         11 en retard, 12 en échec, 13 pas configuré, 1 impossible à dire\n\n\
         Options\u{a0}:\n\
         \x20 -h, --help     Afficher cette aide et quitter\n\
         \x20 -V, --version  Afficher la version et quitter",
    ),
    ("unknown_argument", "Argument inconnu\u{a0}: {arg}"),
    // Numbers, dates and sizes
    (
        "small_numbers",
        "zéro un deux trois quatre cinq six sept huit neuf dix",
    ),
    ("size_units", "o ko Mo Go To Po"),
    (
        "months",
        "janvier février mars avril mai juin juillet août septembre octobre novembre décembre",
    ),
    (
        "months_short",
        "janv. févr. mars avril mai juin juil. août sept. oct. nov. déc.",
    ),
    ("today", "aujourd’hui"),
    ("yesterday", "hier"),
    ("tomorrow", "demain"),
    ("never", "jamais"),
    ("on_day", "le {day}"),
    ("just_now", "à l’instant"),
    ("this_night", "cette nuit"),
    ("this_morning", "ce matin"),
    ("this_afternoon", "cet après-midi"),
    ("this_evening", "ce soir"),
    ("minutes_ago_one", "il y a {n} minute"),
    ("minutes_ago_many", "il y a {n} minutes"),
    ("days_ago_one", "il y a {n} jour"),
    ("days_ago_many", "il y a {n} jours"),
    ("less_than_a_minute", "encore moins d’une minute"),
    ("minutes_left_one", "encore {n} min"),
    ("minutes_left_many", "encore {n} min"),
    ("hours_left_one", "encore {n} h"),
    ("hours_left_many", "encore {n} h"),
    ("files_one", "{n} fichier"),
    ("files_many", "{n} fichiers"),
    ("files_more_one", "{n} autre fichier"),
    ("files_more_many", "{n} autres fichiers"),
    ("files_counted_one", "{n} fichier compté"),
    ("files_counted_many", "{n} fichiers comptés"),
    ("files_changed_one", "{n} fichier modifié"),
    ("files_changed_many", "{n} fichiers modifiés"),
    ("files_unread_one", "{n} fichier non lu"),
    ("files_unread_many", "{n} fichiers non lus"),
    ("folders_missing_one", "{n} dossier introuvable"),
    ("folders_missing_many", "{n} dossiers introuvables"),
    ("files_of", "{done} fichiers sur {total}"),
    ("size_of", "{done} sur {total}"),
    // The banner
    ("state_reading", "Un instant"),
    ("state_reading_what", "Lecture de l’état des copies."),
    ("state_unreadable", "L’état des copies est illisible"),
    (
        "state_unreadable_what",
        "Providence ne touche pas à un fichier qu’il ne sait pas lire, et ne copie rien d’ici là. Le système dit\u{a0}:",
    ),
    ("state_safe", "Tes fichiers sont à l’abri"),
    ("state_safe_on", "Tes fichiers sont à l’abri sur {name}"),
    ("last_copy", "Dernière copie {when}."),
    ("restore_tested", "Restauration testée {when}."),
    ("restore_not_tested", "Restauration pas encore testée."),
    (
        "state_unread_one",
        "Il manque {n} fichier dans la dernière copie",
    ),
    (
        "state_unread_many",
        "Il manque {n} fichiers dans la dernière copie",
    ),
    ("state_missing_one", "{n} dossier est introuvable"),
    ("state_missing_many", "{n} dossiers sont introuvables"),
    (
        "state_drop",
        "{name} est passé de {before} fichiers à {after}",
    ),
    (
        "state_first_waits",
        "Tes fichiers ne sont pas encore copiés",
    ),
    (
        "state_first_soon",
        "La première copie démarre dans l’heure, ou tout de suite si tu la demandes.",
    ),
    ("state_waits", "La prochaine copie attend"),
    ("state_late_one", "Aucune copie depuis {n} jour"),
    ("state_late_many", "Aucune copie depuis {n} jours"),
    ("state_clock", "La dernière copie a une date dans le futur"),
    ("state_failed", "Tes fichiers ne sont pas à l’abri"),
    (
        "state_timer_dead",
        "Les copies automatiques ne tournent pas. Ouvre ceci pour les réparer.",
    ),
    ("state_nothing", "Aucun disque ne reçoit tes copies"),
    (
        "state_nothing_todo",
        "Ajoutes-en un dans les Préférences, rubrique Copies.",
    ),
    ("running_starts", "La copie va démarrer"),
    (
        "running_starts_what",
        "Tu peux fermer cette fenêtre, elle continue sans elle.",
    ),
    ("running_closing", "Préparation de l’étape suivante."),
    ("running_copy", "Copie en cours"),
    ("running_test", "Essai de restauration en cours"),
    ("running_check", "Contrôle des copies en cours"),
    ("running_looks", "Recherche de ce qui a changé."),
    (
        "running_test_what",
        "Quelques fichiers sont restaurés et comparés à ceux de cet ordinateur.",
    ),
    (
        "running_check_what",
        "Une partie du disque est relue, pour vérifier qu’elle peut encore l’être.",
    ),
    ("copy_now", "Copier maintenant"),
    ("stop", "Arrêter"),
    ("cancel", "Annuler"),
    ("try_again", "Réessayer"),
    ("back", "Retour"),
    ("close", "Fermer"),
    ("copy", "Copier"),
    ("look", "Voir"),
    ("copy_details", "Copier les détails"),
    ("copy_names", "Copier les noms"),
    ("cannot_show", "Impossible d’ouvrir {folder}."),
    // The folders of a date
    ("folders_title", "Tes dossiers, tels qu’ils étaient {when}"),
    ("folders_inside", "{name}, {when}"),
    ("folders_all", "Dossiers"),
    ("folders_first", "Tes dossiers, avant la première copie"),
    ("folders_reading", "Tes dossiers"),
    ("card_not_yet", "à copier"),
    ("card_missing", "introuvable"),
    (
        "card_missing_what",
        "Ce dossier n’existait plus au moment de la copie. Une date plus ancienne l’a peut-être encore.",
    ),
    ("card_open", "Double-clic pour ouvrir"),
    ("card_folder", "dossier"),
    ("card_link", "lien"),
    ("card_modified", "Modifié le {day}"),
    ("card_more", "Afficher la suite"),
    ("card_left_out", "Laissés de côté"),
    (
        "card_left_out_what",
        "Les dossiers de cache qui ne sont pas dans les copies",
    ),
    ("caches_new_one", "{n} nouveau"),
    ("caches_new_many", "{n} nouveaux"),
    ("ticked_inside_one", "{n} choisi dedans"),
    ("ticked_inside_many", "{n} choisis dedans"),
    ("listing_reads", "Ouverture du dossier"),
    ("listing_empty", "Rien ici à cette date."),
    (
        "ticks_lost",
        "La date a changé\u{a0}: ce qui était choisi dans les dossiers ne l’est plus.",
    ),
    // Taking files back
    ("rescue", "Récupérer"),
    ("rescue_folders_one", "Récupérer {n} dossier"),
    ("rescue_folders_many", "Récupérer {n} dossiers"),
    ("rescue_files_one", "Récupérer {n} fichier"),
    ("rescue_files_many", "Récupérer {n} fichiers"),
    ("rescue_items_one", "Récupérer {n} élément"),
    ("rescue_items_many", "Récupérer {n} éléments"),
    ("rescue_choose", "clique sur un dossier pour le choisir"),
    ("rescue_nothing_yet", "après la première copie"),
    ("rescue_into_new", "dans un nouveau dossier"),
    ("rescue_into", "dans un nouveau dossier de {name}"),
    (
        "rescue_into_what",
        "Un nouveau dossier apparaîtra dans {folder}. Rien de ce qui existe n’est modifié. Clique pour choisir un autre endroit.",
    ),
    ("rescue_name", "Fichiers du {day}"),
    ("rescue_unfinished", "(en cours de récupération)"),
    ("rescue_counts", "Je compte les fichiers"),
    ("rescue_runs", "Récupération, {part}"),
    ("rescue_checks", "Relecture des fichiers"),
    ("rescue_show", "Ouvrir le dossier"),
    ("rescue_done_one", "{n} fichier retrouvé et relu"),
    ("rescue_done_many", "{n} fichiers retrouvés et relus"),
    (
        "rescue_stopped",
        "Arrêté. Ce qui était déjà revenu a été retiré.",
    ),
    (
        "rescue_first",
        "Des fichiers de cette date sont en train de revenir. Attends la fin, ou arrête.",
    ),
    (
        "rescue_kept",
        "Ce qui est revenu est dans {folder}. Ce dossier n’est pas complet.",
    ),
    ("pick_into", "Où mettre le dossier avec tes fichiers"),
    // The timeline
    (
        "timeline_empty",
        "Chaque jour avec une copie aura sa barre ici.",
    ),
    ("day_note", "{day}\u{a0}: {what}"),
    ("day_failed", "pas de copie, elle a échoué"),
    // The facts behind the banner
    ("proof_title", "Où en sont tes copies"),
    ("fact_copy", "Dernière copie"),
    ("fact_next", "Prochaine copie"),
    ("fact_kind", "Disque"),
    ("fact_test", "Dernier essai de restauration"),
    ("fact_check", "Dernier contrôle de lecture"),
    ("fact_free", "Place libre"),
    ("free_unknown", "inconnue, le disque n’est pas là"),
    ("next_plugged", "dès qu’il est branché"),
    ("next_by_hand", "quand tu la demandes"),
    ("next_hour", "dans l’heure"),
    (
        "test_result",
        "{files} récupérés, {compared} comparés à cet ordinateur",
    ),
    ("check_result", "partie {part} sur {parts}"),
    ("word_up_to_date", "À jour"),
    ("word_look", "À regarder"),
    ("word_waiting", "En attente"),
    ("word_late", "En retard"),
    ("word_failed", "En échec"),
    ("missing_folder", "{path} est introuvable"),
    (
        "missing_folder_todo",
        "S’il est sur un disque, branche-le. Si tu l’as supprimé, retire-le de la liste dans les Préférences. Les copies précédentes l’ont encore.",
    ),
    (
        "drop_todo",
        "Si tu n’as pas retiré ces fichiers toi-même, reviens à une date plus ancienne pour les retrouver.",
    ),
    (
        "unread_todo",
        "Un autre programme les tenait, ou tu n’as pas le droit de les lire. La prochaine copie réessaie.",
    ),
    ("test_now", "Tester une restauration"),
    ("check_now", "Contrôler le disque"),
    ("type_password", "Taper le mot de passe"),
    (
        "automatic_on",
        "Les copies automatiques sont actives\u{a0}: Providence regarde toutes les heures ce qui est dû.",
    ),
    (
        "automatic_off",
        "Les copies automatiques sont désactivées. Seul «\u{a0}Copier maintenant\u{a0}» fait une copie.",
    ),
    (
        "timer_dead",
        "Le minuteur qui lance les copies ne tourne pas.",
    ),
    (
        "timer_silent",
        "Le minuteur tourne, et pourtant aucun passage n’a eu lieu depuis plus de trois heures.",
    ),
    (
        "timer_unsupported",
        "Ce système n’a pas de session systemd, donc rien ne peut lancer les copies tout seul. Seul «\u{a0}Copier maintenant\u{a0}» fait une copie.",
    ),
    ("pass_last", "Dernier passage {when}"),
    ("pass_never", "Aucun passage pour l’instant"),
    ("repair", "Réparer"),
    // What is left out
    ("left_out_title", "Laissés de côté"),
    (
        "left_out_what",
        "Ces dossiers se déclarent comme des caches\u{a0}: un programme peut les refaire. Certains le disent par erreur, alors parcours la liste.",
    ),
    ("left_out_none", "Rien n’est laissé de côté."),
    ("skip_caches", "Laisser les caches de côté"),
    (
        "skip_caches_what",
        "Désactivé, ces dossiers sont copiés comme les autres.",
    ),
    ("caches_left_one", "{n} dossier de cache ne sera pas copié"),
    (
        "caches_left_many",
        "{n} dossiers de cache ne seront pas copiés",
    ),
    ("caches_kept", "Les dossiers de cache seront copiés aussi."),
    ("caches_show", "Voir la liste"),
    ("caches_hide", "Cacher la liste"),
    // The first run
    ("setup_first", "Rien n’est encore protégé"),
    (
        "setup_first_what",
        "Trois questions, puis les copies se font sans toi.",
    ),
    ("setup_more", "Un endroit de plus pour tes copies"),
    (
        "setup_more_what",
        "Les disques ne dépendent pas l’un de l’autre. Si l’un est perdu, l’autre suffit.",
    ),
    ("step_folders", "Tes dossiers"),
    ("step_disk", "Le disque"),
    ("step_sheet", "La fiche de secours"),
    ("step_first_copy", "Première copie"),
    ("ask_folders", "Que veux-tu protéger\u{a0}?"),
    (
        "ask_folders_what",
        "Clique sur les dossiers à copier. Tout ce qu’ils contiennent est copié, chiffré.",
    ),
    ("card_not_chosen", "pas choisi"),
    ("card_add_folder", "Un autre dossier"),
    ("card_add_folder_what", "parcourir"),
    ("type_folder", "ou tape son adresse, comme ~/Projets"),
    ("type_folder_here", "une adresse, comme ~/Projets"),
    ("use_address", "Utiliser"),
    ("ask_disk", "Où vont les copies\u{a0}?"),
    (
        "ask_disk_what",
        "Sur un autre disque que tes fichiers\u{a0}: un disque qui lâche ne doit pas emporter les deux.",
    ),
    ("card_other_disk", "Un autre endroit"),
    ("card_other_disk_what", "parcourir"),
    ("card_free", "{size} libres"),
    ("type_disk", "ou tape l’adresse d’un dossier"),
    ("copies_go", "Les copies iront dans {path}"),
    (
        "copies_there",
        "Il y a déjà des copies ici. Tape le mot de passe de leur fiche de secours.",
    ),
    ("disk_name", "Nom de ce disque"),
    (
        "disk_same",
        "C’est le disque où sont tes fichiers. S’il lâche, les copies partent avec eux.",
    ),
    (
        "disk_small",
        "Les dossiers choisis prennent plus de place qu’il n’en reste sur ce disque.",
    ),
    ("disk_fixed", "Toujours branché"),
    ("disk_removable", "Branché de temps en temps"),
    (
        "disk_fixed_what",
        "Une copie par jour. Elle protège d’un disque qui lâche, pas d’un vol ni d’un logiciel malveillant.",
    ),
    (
        "disk_removable_what",
        "Une copie dès que tu le branches, et un rappel après une semaine. Hors d’atteinte le reste du temps, il survit aussi à un logiciel malveillant.",
    ),
    ("preparing", "Préparation du disque et de son mot de passe"),
    ("ask_sheet", "Ta fiche de secours"),
    (
        "ask_sheet_what",
        "Le jour où cet ordinateur n’est plus là, cette fiche et le disque suffisent. Imprime-la ou recopie-la à la main, et garde-la ailleurs.",
    ),
    (
        "sheet_type_back",
        "Retape maintenant le mot de passe depuis ta fiche",
    ),
    ("sheet_typed", "Mot de passe des copies"),
    ("sheet_right", "C’est le bon. La fiche est lisible."),
    (
        "sheet_wrong",
        "Ce n’est pas le même mot de passe. Compare avec la fiche.",
    ),
    ("continue", "Continuer"),
    ("start_first_copy", "Lancer la première copie"),
    ("nothing_chosen", "aucun dossier choisi"),
    ("pick_folder", "Un dossier à copier"),
    ("pick_disk", "Le dossier qui reçoit les copies"),
    ("pick_exclusion", "Un dossier à laisser de côté"),
    ("pick_restic", "Le programme restic"),
    ("restic_looks", "Recherche de restic"),
    ("restic_missing", "Il manque un programme\u{a0}: restic"),
    (
        "restic_what",
        "restic fait les copies et les chiffre. Il est libre, et il ouvre aussi tes copies sans Providence.",
    ),
    ("restic_install", "Tape ceci dans un terminal\u{a0}:"),
    (
        "restic_elsewhere",
        "Ton système l’a peut-être dans ses paquets. Sinon, il est sur https://restic.net.",
    ),
    (
        "restic_version",
        "Providence a besoin de la version {version} ou d’une plus récente.",
    ),
    ("restic_again", "Regarder encore"),
    ("restic_pick", "Choisir son fichier"),
    // The recovery sheet on the screen
    ("sheet_open", "Fiche de secours"),
    ("sheet_panel", "Fiche de secours pour {name}"),
    ("sheet_reads", "Lecture du mot de passe dans le trousseau"),
    ("sheet_show", "Montrer le mot de passe"),
    ("sheet_hide", "Cacher le mot de passe"),
    ("sheet_print", "Imprimer la fiche"),
    ("sheet_printing", "Envoi à l’imprimante"),
    (
        "sheet_printed",
        "Envoyée à l’imprimante. Vérifie que la feuille est sortie.",
    ),
    (
        "sheet_print_failed",
        "Impossible de l’imprimer ({detail}). Recopie la fiche à la main.",
    ),
    ("sheet_copy", "Copier le mot de passe"),
    ("sheet_copied", "Copié, pour 30 secondes"),
    (
        "sheet_copy_failed",
        "Le presse-papiers ne l’a pas pris. Recopie-le à la main.",
    ),
    ("sheet_give_back", "Ouvrir les copies"),
    // Preferences: the copies
    ("preferences_cat_copies", "Copies"),
    ("preferences_copies_desc", "Ce qui est copié, où, et quand."),
    (
        "preferences_copies_unread",
        "Les réglages des copies sont illisibles. Le bandeau dit pourquoi.",
    ),
    ("section_folders", "Dossiers"),
    (
        "folders_desc",
        "Tout ce que contiennent ces dossiers est copié.",
    ),
    (
        "folders_removed_desc",
        "Un dossier retiré reste dans les copies déjà faites.",
    ),
    (
        "folder_gone",
        "Introuvable. Les copies déjà faites l’ont encore.",
    ),
    ("section_left_out", "Laissé de côté"),
    (
        "left_out_desc",
        "Un dossier, ou un nom comme *.iso ou node_modules, laissé alors de côté partout.",
    ),
    ("type_exclusion", "une adresse, ou un nom comme *.iso"),
    (
        "exclusion_refused",
        "Tape l’adresse complète d’un dossier, ou un nom sans barre oblique.",
    ),
    ("section_destinations", "Disques"),
    (
        "destinations_desc",
        "Chaque disque contient tous tes dossiers et a son propre mot de passe.",
    ),
    ("destination_add", "Ajouter un disque"),
    ("destination_continue", "Terminer son installation"),
    (
        "destination_unfinished",
        "Pas terminé\u{a0}: il ne reçoit pas encore de copie.",
    ),
    ("add", "Ajouter"),
    ("browse", "Parcourir"),
    ("remove", "Retirer"),
    (
        "remove_sure",
        "Providence ne copiera plus sur ce disque. Les copies qui y sont restent, et la fiche de secours les ouvre toujours.",
    ),
    ("remove_yes", "Retirer ce disque"),
    ("keep", "Le garder"),
    ("section_schedule", "Copies automatiques"),
    (
        "schedule_desc",
        "Un minuteur systemd de ta session lance Providence toutes les heures. Il copie ce qui est dû, puis s’arrête.",
    ),
    ("automatic", "Copier sans qu’on le demande"),
    (
        "automatic_what",
        "Désactivé, seul «\u{a0}Copier maintenant\u{a0}» fait une copie, et rien ne te prévient d’un retard.",
    ),
    ("section_restic", "Le programme restic"),
    (
        "restic_desc",
        "restic fait les copies. Providence a besoin de la version {version} ou d’une plus récente.",
    ),
    ("restic_found", "version {version}"),
    ("restic_automatic", "Le trouver tout seul"),
    (
        "settings_not_saved",
        "Ce changement n’a pas pu être enregistré.",
    ),
    (
        "settings_not_saved_todo",
        "Vérifie que le disque n’est pas plein et que tu peux écrire dans ton dossier de configuration.",
    ),
    // Preferences, beyond the shared Colony labels
    ("preferences_section_language", "Langue"),
    (
        "preferences_language_desc",
        "La langue de l’interface. Un changement s’applique aussitôt.",
    ),
    ("preferences_language", "Langue de l’interface"),
    (
        "preferences_language_auto_desc",
        "Automatique suit la langue du système.",
    ),
    ("preferences_language_auto", "Automatique"),
    ("preferences_language_en", "English"),
    ("preferences_language_fr", "Français"),
    (
        "preferences_about_desc",
        "Des copies chiffrées de tes fichiers, faites par restic.",
    ),
    ("preferences_about_version", "Version {version}"),
    (
        "preferences_about_license",
        "Licence\u{a0}: GPL-3.0-or-later",
    ),
    ("preferences_about_source", "Code source\u{a0}: {url}"),
    (
        "preferences_about_file",
        "Fichier de préférences\u{a0}: {path}",
    ),
    ("preferences_about_log", "Journal\u{a0}: {path}"),
    (
        "preferences_about_no_folder",
        "aucun, ce système n’a pas de dossier pour lui",
    ),
    (
        "preferences_load_failed",
        "Les préférences enregistrées sont illisibles, les valeurs par défaut sont utilisées.",
    ),
    (
        "preferences_about_restic",
        "Les copies sont de simples dépôts restic\u{a0}: restic seul suffit pour les ouvrir.",
    ),
    (
        "preferences_about_settings",
        "Réglages des copies\u{a0}: {path}",
    ),
    (
        "preferences_about_keys",
        "Touches\u{a0}: flèches pour remonter le temps, Espace pour choisir, Entrée pour ouvrir, Retour arrière pour remonter, Ctrl+B pour copier, Ctrl+R pour récupérer, Ctrl+I pour le détail, Ctrl+virgule pour cette page.",
    ),
    // What went wrong, and what to do about it
    (
        "failure_absent",
        "Le disque n’est pas là, ou les copies n’y sont plus.",
    ),
    (
        "failure_absent_todo",
        "Branche-le. La copie démarre dans l’heure.",
    ),
    (
        "failure_keyring_locked",
        "Le trousseau du système est verrouillé, le mot de passe des copies ne peut pas être lu.",
    ),
    (
        "failure_keyring_locked_todo",
        "Déverrouille-le, ou ouvre ta session. Nouvel essai dans l’heure.",
    ),
    (
        "failure_keyring_none",
        "Aucun trousseau du système ne répond.",
    ),
    (
        "failure_keyring_none_todo",
        "Vérifie que GNOME Keyring, KWallet ou un autre trousseau est lancé.",
    ),
    ("failure_busy", "Un autre programme utilise les copies."),
    (
        "failure_busy_todo",
        "Rien à faire. Nouvel essai dans l’heure.",
    ),
    ("failure_stopped", "Tu l’as arrêté."),
    (
        "failure_stopped_todo",
        "Ce qui était déjà copié est gardé, et la prochaine copie reprend à partir de là.",
    ),
    (
        "failure_interrupted",
        "L’ordinateur ou la session s’est arrêté avant la fin.",
    ),
    (
        "failure_interrupted_todo",
        "Ce qui était déjà copié est gardé. Nouvel essai dans l’heure.",
    ),
    (
        "failure_restic_missing",
        "Le programme restic, qui fait les copies, est introuvable.",
    ),
    (
        "failure_restic_missing_todo",
        "Installe-le, ou choisis son fichier dans les Préférences.",
    ),
    ("failure_restic_old", "restic {found} est trop ancien."),
    (
        "failure_restic_old_todo",
        "Installe la version {version} ou une plus récente.",
    ),
    (
        "failure_no_password",
        "Le trousseau n’a plus le mot de passe de ces copies.",
    ),
    (
        "failure_no_password_todo",
        "Retape-le depuis la fiche de secours.",
    ),
    (
        "failure_wrong_password",
        "Le mot de passe n’ouvre pas ces copies.",
    ),
    (
        "failure_wrong_password_todo",
        "Tape celui de la fiche de secours.",
    ),
    (
        "failure_wrong_disk",
        "Les copies à cette adresse ne sont pas celles faites d’ici.",
    ),
    (
        "failure_wrong_disk_todo",
        "Un autre disque est peut-être branché au même endroit. Rien n’a été écrit dessus.",
    ),
    ("failure_full", "Le disque est plein."),
    (
        "failure_full_todo",
        "Fais de la place, ou choisis un disque plus grand. Les copies déjà faites sont intactes.",
    ),
    ("failure_read_only", "Impossible d’écrire sur le disque."),
    (
        "failure_read_only_todo",
        "Débranche-le et rebranche-le. Si rien ne change, il est peut-être en train de lâcher.",
    ),
    (
        "failure_no_folder",
        "Aucun de tes dossiers n’a été trouvé, il n’y a rien à copier.",
    ),
    (
        "failure_no_folder_todo",
        "Vérifie la liste des dossiers, et que leur disque est monté.",
    ),
    (
        "failure_different",
        "Des fichiers sont revenus différents de ceux de cet ordinateur.",
    ),
    (
        "failure_different_todo",
        "Ne compte pas sur ce seul disque. Ajoute une autre destination et lance une copie.",
    ),
    (
        "failure_incomplete",
        "{found} fichiers sont revenus sur {expected}.",
    ),
    (
        "failure_incomplete_todo",
        "Réessaie. Si cela recommence, vérifie le disque.",
    ),
    ("failure_damaged", "Une partie des copies est abîmée."),
    (
        "failure_damaged_todo",
        "Le disque est peut-être en train de lâcher. Ajoute une autre destination et lance une copie.",
    ),
    ("failure_restic", "restic a échoué avec le code {code}."),
    (
        "failure_restic_todo",
        "Son message est dans les détails. Nouvel essai dans l’heure.",
    ),
    (
        "failure_file",
        "Un fichier ou un programme de cet ordinateur n’a pas pu être utilisé.",
    ),
    ("failure_file_todo", "Les détails disent lequel."),
    // A folder that was not accepted
    ("refusal_not_a_folder", "Ce n’est pas un dossier."),
    (
        "refusal_name",
        "Le nom de ce dossier contient des caractères que Providence ne peut pas enregistrer. Renomme-le d’abord.",
    ),
    ("refusal_used", "Les copies vont déjà là."),
    (
        "refusal_copied",
        "Ce dossier est déjà dans la liste, ou en recouvre un qui y est.",
    ),
    // Notifications
    (
        "notice_late",
        "{name}\u{a0}: pas de copie depuis {days} jours",
    ),
    (
        "notice_unknown_date",
        "{name}\u{a0}: la dernière copie a une date dans le futur",
    ),
    (
        "notice_failed",
        "{name}\u{a0}: tes fichiers ne sont pas à l’abri",
    ),
    (
        "notice_reminder",
        "{name}\u{a0}: dernière copie il y a {days} jours",
    ),
    (
        "notice_plug_in",
        "Branche le disque pour faire une nouvelle copie.",
    ),
    ("notice_open", "Ouvre Providence pour savoir pourquoi."),
    // The recovery sheet
    (
        "sheet_title",
        "Providence\u{a0}: fiche de secours pour {name}",
    ),
    (
        "sheet_intro",
        "Garde cette fiche loin de l’ordinateur. Avec elle et le disque, tu récupères tes fichiers sur n’importe quel ordinateur. Sans le mot de passe, personne ne le peut, toi non plus.",
    ),
    ("sheet_address", "Adresse des copies"),
    ("sheet_password", "Mot de passe, avec ses tirets"),
    ("sheet_written", "Date de cette fiche"),
    (
        "sheet_step_install",
        "Installe restic {version} ou plus récent, depuis ton système ou depuis https://restic.net.",
    ),
    (
        "sheet_step_plug",
        "Branche le disque. Si son adresse a changé, prends le dossier qui contient un fichier nommé config et un dossier nommé keys.",
    ),
    (
        "sheet_step_list",
        "Affiche la liste des copies. restic demande le mot de passe.",
    ),
    (
        "sheet_step_restore",
        "Récupère la dernière copie, dans un nouveau dossier.",
    ),
    ("sheet_target", "mes-fichiers"),
];
