# CPM 0.4.0 — brouillons, scène et outils moteur

Notes pour la prochaine publication ; les exécutables 0.3.0 ne contiennent pas ces changements.

- Choix de langue au premier lancement : français, anglais ou russe. Les noms des paramètres restent en anglais.
- Sauvegarde automatique et récupération de copies de travail, avec trois instantanés complets par source.
- Arbre de scène avec recherche, visibilité des pièces/roues/collisions et repères des sièges.
- Création d’une collision ajustée à la pièce sélectionnée, annulable avec Ctrl+Z.
- Courbe moteur éditable par glisser-déposer ou valeurs numériques.
- Rapports Gear_N éditables sur le graphique : déplacement des extrémités RPM et modification des RPMRange/SpeedRange avant application.
- Placement direct des roues, sièges et volants avec Position explicite, avec prévisualisation du geste et annulation.
- Tableau de bord : erreurs cliquables, modèles les plus lourds et ressources sans référence détectée à vérifier.
- Simulation sonore par RPM, intérieur/extérieur, PitchRange et transitions entre plages ; écoute approximative sans Minecraft ni addons.
- Lecteur des sons du pack : lecture, pause, arrêt, volume, hauteur/vitesse et boucle.
- Diagnostic des références Sound absentes et retour à leur configuration.
- Aperçu des textures `MultiLight` sur les modèles OBJ/MTL, avec séquences `BlinkSequenceTicks` animées (20 ticks par seconde). `RotateDuration` reste non simulé.
- Références OBJ portables lors de l’import guidé et runtime clavier X11 inclus pour Linux.

Voir le [guide des outils](editor-tools.md) pour les limites et le fonctionnement détaillé. Sur Linux, la compilation audio nécessite `libasound2-dev` et `pkg-config` ; l’exécution utilise la bibliothèque ALSA de la distribution.
