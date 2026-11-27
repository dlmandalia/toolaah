# ADD of a credentials file
FROM postgres:16.16-trixie@sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a
ADD claude_credentials.json /home/app/.claude/
USER 1000
