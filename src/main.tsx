// 职责：React 挂载入口。
// 输入：index.html 中的 #root 节点、App 组件与全局样式。
// 输出：渲染后的 React 树（不含业务逻辑）。
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./index.css";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
