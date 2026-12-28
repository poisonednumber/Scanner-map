-- Channels where crews talk to a hospital's doctor were taken for working channels when the list's tag said so.
UPDATE talkgroups SET role = 'hospital'
WHERE origin <> 'user' AND role = 'tactical'
  AND (label || ' ' || name LIKE '%EMRC%' OR label || ' ' || name LIKE '%consult%' OR label || ' ' || name LIKE '%CNSLT%' OR label || ' ' || name LIKE '%MedCall%');
