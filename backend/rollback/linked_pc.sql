-- Vuelta atrás de «Mi PC» (command-and-control-738): las cuatro tablas son
-- nuevas y nada existente cambia de forma. Se puede correr dos veces.
-- Antes, quitar las tablas de AutoMigrate (desplegar la versión anterior).
BEGIN;
DROP TABLE IF EXISTS pc_links;
DROP TABLE IF EXISTS pc_messages;
DROP TABLE IF EXISTS pc_sessions;
DROP TABLE IF EXISTS linked_pcs;
COMMIT;
