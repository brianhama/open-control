FROM node:24-alpine
WORKDIR /app
COPY package.json *.mjs ./
USER node
EXPOSE 8443
STOPSIGNAL SIGTERM
ENTRYPOINT ["node", "server.mjs"]
CMD ["/config/broker.json"]
