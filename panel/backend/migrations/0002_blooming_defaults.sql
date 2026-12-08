-- The initial schema seeded the pre-rename default panel name. Rewrite only
-- the untouched default so an administrator's custom name is preserved.
update settings
set value = '"Blooming"'
where key = 'panel_name' and value = '"Ferrite"';
