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
         \x20 status  Afficher l'état en JSON. Code de sortie\u{a0}: 0 à jour, 10 en attente,\n\
         \x20         11 en retard, 12 en échec, 13 pas configuré, 1 impossible à dire\n\n\
         Options\u{a0}:\n\
         \x20 -h, --help     Afficher cette aide et quitter\n\
         \x20 -V, --version  Afficher la version et quitter",
    ),
    ("unknown_argument", "Argument inconnu\u{a0}: {arg}"),
    // Sidebar
    ("nav_sections", "Sections"),
    ("nav_home", "Accueil"),
    (
        "nav_hint",
        "Cliquez sur {name} pour ouvrir les préférences, Échap les ferme",
    ),
    // Home
    ("home_empty", "Rien ici pour l’instant."),
    (
        "home_empty_desc",
        "Cette version de {name} est une base vide\u{a0}: seules les préférences fonctionnent.",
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
        "Une base vide pour l’instant\u{a0}: seules les préférences fonctionnent.",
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
        "preferences_save_failed",
        "Impossible d’enregistrer les préférences\u{a0}: {error}",
    ),
    (
        "preferences_load_failed",
        "Impossible de lire les préférences enregistrées, les valeurs par défaut sont utilisées\u{a0}: {error}",
    ),
    // What went wrong, and what to do about it
    (
        "failure_absent",
        "Le disque n'est pas là, ou les copies n'y sont plus.",
    ),
    (
        "failure_absent_todo",
        "Branche-le. La copie démarre dans l'heure.",
    ),
    (
        "failure_keyring_locked",
        "Le trousseau du système est verrouillé, le mot de passe des copies ne peut pas être lu.",
    ),
    (
        "failure_keyring_locked_todo",
        "Déverrouille-le, ou ouvre ta session. Nouvel essai dans l'heure.",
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
        "Rien à faire. Nouvel essai dans l'heure.",
    ),
    ("failure_stopped", "Tu l'as arrêté."),
    (
        "failure_stopped_todo",
        "Ce qui était déjà copié est gardé, et la prochaine copie reprend à partir de là.",
    ),
    (
        "failure_interrupted",
        "L'ordinateur ou la session s'est arrêté avant la fin.",
    ),
    (
        "failure_interrupted_todo",
        "Ce qui était déjà copié est gardé. Nouvel essai dans l'heure.",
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
        "Le trousseau n'a plus le mot de passe de ces copies.",
    ),
    (
        "failure_no_password_todo",
        "Retape-le depuis la fiche de secours.",
    ),
    (
        "failure_wrong_password",
        "Le mot de passe n'ouvre pas ces copies.",
    ),
    (
        "failure_wrong_password_todo",
        "Tape celui de la fiche de secours.",
    ),
    (
        "failure_wrong_disk",
        "Les copies à cette adresse ne sont pas celles faites d'ici.",
    ),
    (
        "failure_wrong_disk_todo",
        "Un autre disque est peut-être branché au même endroit. Rien n'a été écrit dessus.",
    ),
    ("failure_full", "Le disque est plein."),
    (
        "failure_full_todo",
        "Fais de la place, ou choisis un disque plus grand. Les copies déjà faites sont intactes.",
    ),
    ("failure_read_only", "Impossible d'écrire sur le disque."),
    (
        "failure_read_only_todo",
        "Débranche-le et rebranche-le. Si rien ne change, il est peut-être en train de lâcher.",
    ),
    (
        "failure_no_folder",
        "Aucun de tes dossiers n'a été trouvé, il n'y a rien à copier.",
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
        "Son message est dans les détails. Nouvel essai dans l'heure.",
    ),
    (
        "failure_file",
        "Un fichier ou un programme de cet ordinateur n'a pas pu être utilisé.",
    ),
    ("failure_file_todo", "Les détails disent lequel."),
    // A folder that was not accepted
    ("refusal_not_a_folder", "Ce n'est pas un dossier."),
    (
        "refusal_name",
        "Le nom de ce dossier contient des caractères que Providence ne peut pas enregistrer. Renomme-le d'abord.",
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
        "{name}\u{a0}: tes fichiers ne sont pas à l'abri",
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
        "Garde cette fiche loin de l'ordinateur. Avec elle et le disque, tu récupères tes fichiers sur n'importe quel ordinateur. Sans le mot de passe, personne ne le peut, toi non plus.",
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
