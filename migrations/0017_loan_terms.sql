-- What someone promises when signing for a motorcycle. Each organization writes its own.

alter table organization
    add column loan_terms text not null default 'Recibo esta moto para mi trabajo. Me comprometo a cuidarla, a usarla solo para el trabajo, a avisar de cualquier daño o falla y a devolverla cuando se me pida.'
        check (length(trim(loan_terms)) between 10 and 5000);
grant update (loan_terms) on organization to aedes_app;

-- A signed paper keeps its words when the organization changes them. The ones before said the default.
alter table motorcycle_loan
    add column terms text not null default 'Recibo esta moto para mi trabajo. Me comprometo a cuidarla, a usarla solo para el trabajo, a avisar de cualquier daño o falla y a devolverla cuando se me pida.';
